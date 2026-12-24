//! Vulkan compute & depth-only shadow-map pipeline manager for 3D-only Post-FX:
//!   - 2048x2048 True 3D PCF Soft Shadow Map (reusing KIU's own translated skeletal vertex shaders!)
//!   - Metric 3D Screen-Space Ray-Marched Sun Contact Shadows along live `REG_LIGHTS` sun vector
//!   - Scale-Invariant Horizon-Based GTAO + Multi-Bounce Colored AO + 9-Tap Bilateral Denoise
//!   - 5-Level Karis/Tent HDR Bloom
//!   - 3-Mode Scene-Aware Dynamic Bokeh DoF + GPU-Resident Auto-Focus & Live Sky-Tint
//!   - White-Point-Calibrated Linear-Light AgX Crisp / ACES Filmic Composite

use std::collections::HashMap;
use std::time::Instant;

use ash::vk;

use super::{
    Buffer, Compute, DepthMap, Hardware, Image, ReplayOp, SHADING_WORDS, Wrap,
    COLOR_FORMAT, hw_wbuffer, vk_error,
};

const POST_FX_AUTOFOCUS_SPIRV: &[u8] = include_bytes!("../../../shaders/post_fx_autofocus.comp.spv");
const POST_FX_GTAO_SPIRV: &[u8] = include_bytes!("../../../shaders/post_fx_gtao.comp.spv");
const POST_FX_SHADOWS_SPIRV: &[u8] = include_bytes!("../../../shaders/post_fx_shadows.comp.spv");
const POST_FX_BILATERAL_SPIRV: &[u8] = include_bytes!("../../../shaders/post_fx_bilateral.comp.spv");
const POST_FX_SSGI_BLUR_SPIRV: &[u8] = include_bytes!("../../../shaders/post_fx_ssgi_blur.comp.spv");
const POST_FX_BLOOM_SPIRV: &[u8] = include_bytes!("../../../shaders/post_fx_bloom.comp.spv");
const POST_FX_DOF_SPIRV: &[u8] = include_bytes!("../../../shaders/post_fx_dof.comp.spv");
const POST_FX_COMPOSITE_SPIRV: &[u8] = include_bytes!("../../../shaders/post_fx_composite.comp.spv");

const HDR_FORMAT: vk::Format = vk::Format::R16G16B16A16_SFLOAT;
const STATE_BUFFER_BYTES: u64 = 64;
const SHADOW_UBO_BYTES: u64 = 256;
const SHADOW_MAP_RES: u32 = 2048;
const MAX_SHADOW_CASTERS: usize = 512;

/// Offset (in `u32` words) of `viewport` inside `SHADING_WORDS` (`hardware.rs:6335`).
/// Layout: `96*4 (floats) + 4*4 (ints) + 4 (flags) + 24 (semantics) + 4 (depth_map) = 432`.
const SHADING_VIEWPORT_WORD: usize = 96 * 4 + 4 * 4 + 4 + 24 + 4;

pub(super) struct PostFxPipelines {
    autofocus: Compute,
    gtao: Compute,
    shadows: Compute,
    bilateral: Compute,
    ssgi_blur: Compute,
    bloom: Compute,
    dof: Compute,
    composite: Compute,
}

pub(super) struct PostFxTargetSet {
    width: u32,
    height: u32,
    scene_copy: Image,
    ao_raw: Image,
    ao_temp: Image,
    ao_blur: Image,
    ssgi_raw: Image,
    ssgi_temp: Image,
    ssgi_blur: Image,
    shadow_raw: Image,
    shadow_temp: Image,
    shadow_blur: Image,
    bloom_down: [Image; 5],
    bloom_down_sizes: [(u32, u32); 5],
    bloom_up: [Image; 4],
    dof_half: Image,
    half_size: (u32, u32),
}

/// One opaque 3D draw captured from the current batch for the 2048x2048 shadow map pass.
/// All ring offsets (`inputs_offset`, `index_offset`) belong strictly to `batch == self.batch`
/// and are cleared whenever `Hardware::submit()` swaps `self.ring`.
#[derive(Clone)]
pub(super) struct ShadowCaster {
    vertex_module: vk::ShaderModule,
    proj_slot: usize,
    wzyx: bool,
    shading_words: Vec<u32>,
    inputs_offset: u64,
    inputs_size: u64,
    index_offset: u64,
    index_count: u32,
    alpha_tested: bool,
    cull: vk::CullModeFlags,
    is_lit: bool,
}

#[derive(Clone, Copy)]
struct ShadowMatrices {
    inv_proj: [[f32; 4]; 4],
    /// Maps Camera View-Space -> Shadow NDC `(sx, sy in [-1,1], sz in [0,1])` for compute sampling.
    shadow_sample: [[f32; 4]; 4],
    /// Same as `shadow_sample` with Row 2 negated so translated vertex shader epilogue
    /// `gl_Position.z = -position.z` lands cleanly in Vulkan `[0, 1]`!
    shadow_shader: [[f32; 4]; 4],
    z_near: f32,
    z_far: f32,
    shadow_radius: f32,
    shadow_depth_half: f32,
}

/// Immutable shadow state captured on the real frame so interpolated twin / replay
/// frames apply identical 3D shadow maps, contact shadows, and indoor-room weighting
/// without 30 Hz shadow strobing.
#[derive(Clone, Copy)]
pub(super) struct ShadowReplaySnapshot {
    camera_proj: [[f32; 4]; 4],
    mats: ShadowMatrices,
    sun_dir: [f32; 3],
    is_indoor_baked: bool,
    has_shadow_map: bool,
}

/// Per-frame 3D camera projection, live sun light, and shadow-casting draws.
pub(super) struct ShadowFrame {
    camera_proj: Option<[[f32; 4]; 4]>,
    camera_proj_from_lit: bool,
    camera_proj_slot: usize,
    camera_proj_wzyx: bool,
    sun_dir: Option<[f32; 3]>,
    sun_color: [f32; 3],
    /// Dominant opaque lit actor/world directional light (tracked by largest vertex count
    /// so tiny translucent glass/FX draws never hijack the world sun vector!).
    dominant_lit_dir: Option<[f32; 3]>,
    dominant_lit_diff: f32,
    dominant_lit_verts: u32,
    /// Minimum dot product across all opaque lit directional lights this frame (`1.0` when all
    /// actors share a consistent outdoor sun; `< 0.90` when indoor objects use conflicting fills).
    first_lit_dir: Option<[f32; 3]>,
    sun_min_dot: f32,
    /// Total opaque 3D vertices rendered WITHOUT PICA200 lighting (static baked-lightmap rooms).
    unlit_opaque_verts: u32,
    last_sun_dir: Option<[f32; 3]>,
    last_indoor_baked: bool,
    /// Main lit 3D world camera projection persisted from the previous frame so early unlit
    /// skybox / backdrop passes (which use a separate sky frustum!) never receive PBR shading.
    last_world_proj: Option<[[f32; 4]; 4]>,
    last_world_proj_scene: crate::PostFxSceneMode,
    casters: Vec<ShadowCaster>,
    caster_batch: u64,
    alpha_tested_count: usize,
    /// When a mid-frame `Hardware::submit()` (e.g. Land Battle write-back) occurs before Post-FX,
    /// we flush all captured casters into `shadow_map` BEFORE swapping `self.ring` and keep the
    /// exact matrices here so Post-FX consumes the complete 2048x2048 Land Battle shadow map!
    prerendered_mats: Option<ShadowMatrices>,
    prerendered_sun_dir: Option<[f32; 3]>,
    prerendered_casters: usize,
    prerendered_indoor: bool,
    /// Most recent real frame's resolved shadow snapshot, reused by interpolated twin frames
    /// (`portraits_twin` / `display_transfer_twin`) so shadows never strobe ON/OFF at 30 Hz.
    last_rendered: Option<ShadowReplaySnapshot>,
}

impl Default for ShadowFrame {
    fn default() -> Self {
        Self {
            camera_proj: None,
            camera_proj_from_lit: false,
            camera_proj_slot: 0,
            camera_proj_wzyx: false,
            sun_dir: None,
            sun_color: [0.0; 3],
            dominant_lit_dir: None,
            dominant_lit_diff: 0.0,
            dominant_lit_verts: 0,
            first_lit_dir: None,
            sun_min_dot: 1.0,
            unlit_opaque_verts: 0,
            last_sun_dir: None,
            last_indoor_baked: false,
            last_world_proj: None,
            last_world_proj_scene: crate::PostFxSceneMode::Showcase,
            casters: Vec::new(),
            caster_batch: 0,
            alpha_tested_count: 0,
            prerendered_mats: None,
            prerendered_sun_dir: None,
            prerendered_casters: 0,
            prerendered_indoor: false,
            last_rendered: None,
        }
    }
}

impl ShadowFrame {
    pub(super) fn clear_casters(&mut self) {
        self.casters.clear();
        self.alpha_tested_count = 0;
    }

    pub(super) fn clear_for_next_frame(&mut self) {
        if let Some(dir) = self.dominant_lit_dir.or(self.sun_dir) {
            self.last_sun_dir = Some(dir);
        }
        if self.camera_proj_from_lit {
            if let Some(proj) = self.camera_proj {
                self.last_world_proj = Some(proj);
                self.last_world_proj_scene = crate::post_fx_scene_mode();
            }
        }
        self.camera_proj = None;
        self.camera_proj_from_lit = false;
        self.camera_proj_slot = 0;
        self.sun_dir = None;
        self.dominant_lit_dir = None;
        self.dominant_lit_diff = 0.0;
        self.dominant_lit_verts = 0;
        self.first_lit_dir = None;
        self.sun_min_dot = 1.0;
        self.unlit_opaque_verts = 0;
        self.casters.clear();
        self.alpha_tested_count = 0;
        self.prerendered_mats = None;
        self.prerendered_sun_dir = None;
        self.prerendered_casters = 0;
        self.prerendered_indoor = false;
    }

    pub(super) fn clear_all(&mut self) {
        self.clear_for_next_frame();
        self.last_sun_dir = None;
        self.last_indoor_baked = false;
        self.last_world_proj = None;
        self.last_rendered = None;
    }

    /// Detects enclosed indoor rooms whose static walls/floor/ceiling use baked lightmaps
    /// (`UNLIT` room shells) while dynamic characters only receive dim, horizontal, or
    /// mutually conflicting fill lights (no coherent outdoor sun).
    fn is_indoor_baked(&self, scene_mode: crate::PostFxSceneMode) -> bool {
        if scene_mode != crate::PostFxSceneMode::LandBattle {
            return false;
        }
        if self.unlit_opaque_verts < 1200 {
            return false;
        }
        let conflicting_fills = self.sun_min_dot < 0.90;
        let dim_fill = self.dominant_lit_dir.is_some() && self.dominant_lit_diff <= 0.45;
        let headlamp_fill = self.dominant_lit_dir.is_some_and(|d| d[1] < 0.22);
        conflicting_fills || dim_fill || headlamp_fill
    }

    /// Returns `(sun_dir_view_space, is_indoor_baked)`.
    /// Outdoors uses KIU's live world sun; enclosed baked-light rooms use soft vertical
    /// overhead hall lighting so shadows ground Pit/props cleanly without contradicting lamps.
    fn resolve_shadow_light(&self, scene_mode: crate::PostFxSceneMode) -> ([f32; 3], bool) {
        if self.is_indoor_baked(scene_mode) {
            return (normalize3([0.0, 0.96, 0.26]), true);
        }
        let dir = self
            .dominant_lit_dir
            .or(self.sun_dir)
            .or(self.last_sun_dir)
            .unwrap_or_else(|| normalize3([0.35, 0.85, 0.40]));
        (dir, false)
    }
}

pub(super) struct PostFxRuntime {
    pipelines: Option<PostFxPipelines>,
    targets: Vec<PostFxTargetSet>,
    state_buf: Option<Buffer>,
    state_initialized: bool,
    shadow_ubo: Option<Buffer>,
    shadow_map: Option<Image>,
    shadow_pipelines: HashMap<vk::ShaderModule, vk::Pipeline>,
    shadow_frame: ShadowFrame,
    last_time: Option<Instant>,
    diag_frames: u64,
}

impl Default for PostFxRuntime {
    fn default() -> Self {
        Self {
            pipelines: None,
            targets: Vec::new(),
            state_buf: None,
            state_initialized: false,
            shadow_ubo: None,
            shadow_map: None,
            shadow_pipelines: HashMap::new(),
            shadow_frame: ShadowFrame::default(),
            last_time: None,
            diag_frames: 0,
        }
    }
}

impl PostFxRuntime {
    pub(super) fn clear_shadow_casters(&mut self) {
        self.shadow_frame.clear_casters();
    }

    pub(super) fn clear_shadow_frame_for_next_frame(&mut self) {
        self.shadow_frame.clear_for_next_frame();
    }

    pub(super) fn clear_shadow_frame_all(&mut self) {
        self.shadow_frame.clear_all();
    }

    /// Returns true when the current staged vertex-shader uniform block carries a true 3D
    /// world perspective projection matrix (filtering out 2D orthographic menus/HUD/portraits
    /// AND separate unlit skybox/backdrop passes that use a distinct sky frustum!).
    pub(super) fn is_3d_world_pbr_draw(
        &self,
        shading_words: &[u32],
        is_lit: bool,
        scene_mode: crate::PostFxSceneMode,
    ) -> bool {
        if shading_words.len() < SHADING_WORDS {
            return false;
        }
        let Some((_, _, proj)) = detect_proj_matrix(shading_words) else {
            return false;
        };
        if is_lit {
            return true;
        }
        let world_proj = if self.shadow_frame.camera_proj_from_lit {
            self.shadow_frame.camera_proj
        } else if self.shadow_frame.last_world_proj_scene == scene_mode {
            self.shadow_frame.last_world_proj
        } else {
            None
        };
        if let Some(ref wp) = world_proj {
            if !proj_matrices_match(wp, &proj) {
                return false;
            }
        }
        true
    }

    /// Returns the live chapter view-space key light direction and indoor-room flag
    /// for real-time PBR shading inside `raster.frag`.
    pub(super) fn live_pbr_light(&self) -> ([f32; 3], bool) {
        let mode = crate::post_fx_scene_mode();
        let (dir, indoor_now) = self.shadow_frame.resolve_shadow_light(mode);
        let indoor = indoor_now || self.shadow_frame.last_indoor_baked;
        if indoor {
            (normalize3([0.0, 0.96, 0.26]), true)
        } else {
            (dir, false)
        }
    }
}

/// Detects the active 3D perspective projection matrix directly from a vertex shader's
/// `float_uniforms` array BEFORE staging/pipeline selection (for hardware Phong Tessellation).
pub(super) fn detect_proj_from_float_uniforms(float_uniforms: &[[f32; 4]; 96]) -> Option<[[f32; 4]; 4]> {
    for slot in [86usize, 0, 4, 82] {
        let mut m = [[0.0f32; 4]; 4];
        let mut finite = true;
        for r in 0..4 {
            let row = float_uniforms[slot + r];
            if !row.iter().all(|v| v.is_finite()) {
                finite = false;
                break;
            }
            m[r] = row;
        }
        if !finite {
            continue;
        }
        if is_perspective_proj(&m) && invert_mat4_f64(&m).is_some() {
            return Some(m);
        }
        let mut m_rev = [[0.0f32; 4]; 4];
        for r in 0..4 {
            m_rev[r] = [m[r][3], m[r][2], m[r][1], m[r][0]];
        }
        if is_perspective_proj(&m_rev) && invert_mat4_f64(&m_rev).is_some() {
            return Some(m_rev);
        }
    }
    None
}

fn push_u32_bytes(words: &[u32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(words.len() * 4);
    for &w in words {
        out.extend_from_slice(&w.to_le_bytes());
    }
    out
}

#[inline]
fn read_mat4_at_slot(words: &[u32], slot: usize) -> Option<[[f32; 4]; 4]> {
    let base = slot * 4;
    if base + 16 > words.len() {
        return None;
    }
    let mut m = [[0.0f32; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            let v = f32::from_bits(words[base + r * 4 + c]);
            if !v.is_finite() {
                return None;
            }
            m[r][c] = v;
        }
    }
    Some(m)
}

/// Validates whether `m` is a genuine 3D perspective projection matrix
/// (supporting both standard and Nintendo 3DS 90°-rotated portrait matrices,
/// while strictly rejecting orthographic 2D HUD and affine bone/model-view matrices).
fn is_perspective_proj(m: &[[f32; 4]; 4]) -> bool {
    // Perspective divide row must be [0, 0, ±1, 0].
    if m[3][0].abs() > 1e-4 || m[3][1].abs() > 1e-4 || m[3][3].abs() > 1e-4 {
        return false;
    }
    if !(0.5..=2.0).contains(&m[3][2].abs()) {
        return false;
    }
    // Depth row maps view Z -> clip Z with no lateral shear.
    if m[2][0].abs() > 1e-3 || m[2][1].abs() > 1e-3 {
        return false;
    }
    if !(1e-6..=1e3).contains(&m[2][2].abs()) || !(1e-6..=1e7).contains(&m[2][3].abs()) {
        return false;
    }
    // Upper-left 2x2 focal submatrix must be axis-aligned (either standard or 90°-rotated 3DS).
    let std_axis = m[0][0].abs() > 0.15
        && m[1][1].abs() > 0.15
        && m[0][1].abs() < 0.08
        && m[1][0].abs() < 0.08;
    let rot_axis = m[0][1].abs() > 0.15
        && m[1][0].abs() > 0.15
        && m[0][0].abs() < 0.08
        && m[1][1].abs() < 0.08;
    if !std_axis && !rot_axis {
        return false;
    }
    let det2 = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    if !(0.05..=250.0).contains(&det2.abs()) {
        return false;
    }
    true
}

/// Detects the active 3D perspective projection matrix inside `SHADING_WORDS` float uniforms.
/// Checks KIU's primary NintendoWare `nw::gfx` uber-shader slot (`86`) first, then secondary
/// 3D shader slot (`0`), plus fallback slots (`4`, `82`). Supports both normal (`xyzw`) and
/// PICA `.wzyx`-swizzled uniform rows!
fn detect_proj_matrix(words: &[u32]) -> Option<(usize, bool, [[f32; 4]; 4])> {
    for slot in [86usize, 0, 4, 82] {
        if let Some(m) = read_mat4_at_slot(words, slot) {
            if is_perspective_proj(&m) && invert_mat4_f64(&m).is_some() {
                return Some((slot, false, m));
            }
            let mut m_rev = [[0.0f32; 4]; 4];
            for r in 0..4 {
                m_rev[r] = [m[r][3], m[r][2], m[r][1], m[r][0]];
            }
            if is_perspective_proj(&m_rev) && invert_mat4_f64(&m_rev).is_some() {
                return Some((slot, true, m_rev));
            }
        }
    }
    None
}

fn proj_matrices_match(a: &[[f32; 4]; 4], b: &[[f32; 4]; 4]) -> bool {
    for r in 0..4 {
        for c in 0..4 {
            let tol = if r == 2 && c == 3 {
                a[r][c].abs().max(1.0) * 1e-2
            } else {
                2e-2
            };
            if (a[r][c] - b[r][c]).abs() > tol {
                return false;
            }
        }
    }
    true
}

/// High-precision Gauss-Jordan 4x4 matrix inversion in `f64` so even extreme
/// perspective near/far ratios invert cleanly without precision loss.
fn invert_mat4_f64(m: &[[f32; 4]; 4]) -> Option<[[f32; 4]; 4]> {
    let mut aug = [[0.0f64; 8]; 4];
    for r in 0..4 {
        for c in 0..4 {
            aug[r][c] = m[r][c] as f64;
        }
        aug[r][4 + r] = 1.0;
    }
    for col in 0..4 {
        let mut pivot_row = col;
        let mut pivot_abs = aug[col][col].abs();
        for r in (col + 1)..4 {
            let v = aug[r][col].abs();
            if v > pivot_abs {
                pivot_abs = v;
                pivot_row = r;
            }
        }
        if pivot_abs < 1e-12 {
            return None;
        }
        if pivot_row != col {
            aug.swap(col, pivot_row);
        }
        let inv_diag = 1.0 / aug[col][col];
        for c in 0..8 {
            aug[col][c] *= inv_diag;
        }
        for r in 0..4 {
            if r != col {
                let f = aug[r][col];
                if f != 0.0 {
                    for c in 0..8 {
                        aug[r][c] -= f * aug[col][c];
                    }
                }
            }
        }
    }
    let mut out = [[0.0f32; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            let v = aug[r][4 + c] as f32;
            if !v.is_finite() {
                return None;
            }
            out[r][c] = v;
        }
    }
    Some(out)
}

#[inline]
fn mul_mat4_vec4(m: &[[f32; 4]; 4], v: [f32; 4]) -> [f32; 4] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2] + m[0][3] * v[3],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2] + m[1][3] * v[3],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2] + m[2][3] * v[3],
        m[3][0] * v[0] + m[3][1] * v[1] + m[3][2] * v[2] + m[3][3] * v[3],
    ]
}

#[inline]
fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let len = dot3(v, v).sqrt();
    if len > 1e-6 {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        [0.35, 0.85, 0.40]
    }
}

fn unproject_center_z(inv_proj: &[[f32; 4]; 4], d_raw: f32) -> Option<[f32; 3]> {
    let v4 = mul_mat4_vec4(inv_proj, [0.0, 0.0, -d_raw, 1.0]);
    if v4[3].abs() < 1e-6 {
        return None;
    }
    let inv_w = 1.0 / v4[3];
    let p = [v4[0] * inv_w, v4[1] * inv_w, v4[2] * inv_w];
    if p.iter().all(|x| x.is_finite()) {
        Some(p)
    } else {
        None
    }
}

fn build_shadow_matrices(
    proj: &[[f32; 4]; 4],
    sun_dir: [f32; 3],
    scene_mode: crate::PostFxSceneMode,
    is_indoor: bool,
) -> Option<ShadowMatrices> {
    let inv_proj = invert_mat4_f64(proj)?;
    let p_near = unproject_center_z(&inv_proj, 0.0)?;
    let p_mid = unproject_center_z(&inv_proj, 0.5)?;
    let p_far = unproject_center_z(&inv_proj, 0.99)?;

    let z_near = dot3(p_near, p_near).sqrt().clamp(1e-3, 1e4);
    let z_far = dot3(p_far, p_far).sqrt().max(z_near * 10.0);
    let cam_fwd = normalize3([
        p_mid[0] - p_near[0],
        p_mid[1] - p_near[1],
        p_mid[2] - p_near[2],
    ]);

    // Scale shadow frustum proportionally to KIU's exact world-unit scale (`z_near`),
    // keeping Pit, nearby enemies, and foreground floors inside the frustum with zero bottom seam!
    let (rad_mult, focus_frac) = if is_indoor {
        (24.0f32, 0.46f32)
    } else {
        match scene_mode {
            crate::PostFxSceneMode::AirBattle => (45.0f32, 0.72f32),
            crate::PostFxSceneMode::LandBattle => (36.0f32, 0.52f32),
            crate::PostFxSceneMode::Showcase | crate::PostFxSceneMode::Menu2d => (24.0f32, 0.55f32),
        }
    };
    let shadow_radius = (z_near * rad_mult).clamp(z_near * 12.0, (z_far * 0.50).max(z_near * 12.0));
    let shadow_depth_half = (shadow_radius * 3.2).max(z_near * 45.0);
    let focus_dist = shadow_radius * focus_frac;
    let center = [
        cam_fwd[0] * focus_dist,
        cam_fwd[1] * focus_dist,
        cam_fwd[2] * focus_dist,
    ];

    let l = normalize3(sun_dir);
    let ref_up = if l[1].abs() < 0.92 {
        [0.0, 1.0, 0.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let r = normalize3(cross3(ref_up, l));
    let u = normalize3(cross3(l, r));

    // Texel-grid snap shadow frustum center to eliminate sub-texel shadow edge shimmer.
    let texel_world = (2.0 * shadow_radius) / SHADOW_MAP_RES as f32;
    let cx = (dot3(r, center) / texel_world).floor() * texel_world;
    let cy = (dot3(u, center) / texel_world).floor() * texel_world;
    let cz = dot3(l, center);

    let inv_rad = 1.0 / shadow_radius;
    let inv_2h = 1.0 / (2.0 * shadow_depth_half);

    // Row 2 maps dot(l, v) = cz + H (closest to sun) -> 0.0, cz - H (farthest) -> 1.0.
    let shadow_sample = [
        [r[0] * inv_rad, r[1] * inv_rad, r[2] * inv_rad, -cx * inv_rad],
        [u[0] * inv_rad, u[1] * inv_rad, u[2] * inv_rad, -cy * inv_rad],
        [
            -l[0] * inv_2h,
            -l[1] * inv_2h,
            -l[2] * inv_2h,
            (cz + shadow_depth_half) * inv_2h,
        ],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let mut shadow_shader = shadow_sample;
    for c in 0..4 {
        shadow_shader[2][c] = -shadow_sample[2][c];
    }

    Some(ShadowMatrices {
        inv_proj,
        shadow_sample,
        shadow_shader,
        z_near,
        z_far,
        shadow_radius,
        shadow_depth_half,
    })
}

fn pack_shadow_ubo(
    proj: &[[f32; 4]; 4],
    inv_proj: &[[f32; 4]; 4],
    shadow_sample: &[[f32; 4]; 4],
    sun_dir: [f32; 3],
    has_shadow_map: bool,
    shadow_softness: f32,
    z_near: f32,
    shadow_radius: f32,
    shadow_depth_half: f32,
    half_size: (u32, u32),
    depth_uv_scale: [f32; 2],
    mode_flags: u32,
) -> [u8; SHADOW_UBO_BYTES as usize] {
    let mut words = [0u32; 64];
    let mut at = 0usize;
    for mat in [proj, inv_proj, shadow_sample] {
        for row in mat {
            for &val in row {
                words[at] = val.to_bits();
                at += 1;
            }
        }
    }
    // sun_dir (vec4)
    words[at] = sun_dir[0].to_bits();
    words[at + 1] = sun_dir[1].to_bits();
    words[at + 2] = sun_dir[2].to_bits();
    words[at + 3] = (if has_shadow_map { 1.0f32 } else { 0.0f32 }).to_bits();
    at += 4;
    // tuning (vec4)
    words[at] = shadow_softness.to_bits();
    words[at + 1] = z_near.to_bits();
    words[at + 2] = shadow_radius.to_bits();
    words[at + 3] = shadow_depth_half.to_bits();
    at += 4;
    // screen_info (vec4)
    words[at] = (half_size.0 as f32).to_bits();
    words[at + 1] = (half_size.1 as f32).to_bits();
    words[at + 2] = depth_uv_scale[0].to_bits();
    words[at + 3] = depth_uv_scale[1].to_bits();
    at += 4;
    // mode_flags (uvec4)
    words[at] = mode_flags;
    words[at + 1] = SHADOW_MAP_RES;
    words[at + 2] = 0;
    words[at + 3] = 0;

    let mut bytes = [0u8; SHADOW_UBO_BYTES as usize];
    for (i, &w) in words.iter().enumerate() {
        bytes[i * 4..(i + 1) * 4].copy_from_slice(&w.to_le_bytes());
    }
    bytes
}

impl Hardware {
    pub(super) fn destroy_post_fx(&mut self) {
        let rt = std::mem::take(&mut self.post_fx);
        for set in &rt.targets {
            self.destroy_post_fx_target_set(set);
        }
        if let Some(img) = &rt.shadow_map {
            self.destroy_image(img);
        }
        // SAFETY: caller ensures GPU is idle (`Drop` waits for idle first).
        unsafe {
            for &pipeline in rt.shadow_pipelines.values() {
                self.device.destroy_pipeline(pipeline, None);
            }
            for buf in [rt.state_buf.as_ref(), rt.shadow_ubo.as_ref()].into_iter().flatten() {
                self.device.destroy_buffer(buf.buffer, None);
                self.device.free_memory(buf.memory, None);
            }
            if let Some(p) = &rt.pipelines {
                for compute in [
                    &p.autofocus,
                    &p.gtao,
                    &p.shadows,
                    &p.bilateral,
                    &p.ssgi_blur,
                    &p.bloom,
                    &p.dof,
                    &p.composite,
                ] {
                    self.device.destroy_pipeline(compute.pipeline, None);
                    self.device.destroy_pipeline_layout(compute.layout, None);
                    self.device.destroy_descriptor_set_layout(compute.set_layout, None);
                    self.device.destroy_shader_module(compute.shader, None);
                }
            }
        }
    }

    fn destroy_post_fx_target_set(&self, set: &PostFxTargetSet) {
        self.destroy_image(&set.scene_copy);
        self.destroy_image(&set.ao_raw);
        self.destroy_image(&set.ao_temp);
        self.destroy_image(&set.ao_blur);
        self.destroy_image(&set.ssgi_raw);
        self.destroy_image(&set.ssgi_temp);
        self.destroy_image(&set.ssgi_blur);
        self.destroy_image(&set.shadow_raw);
        self.destroy_image(&set.shadow_temp);
        self.destroy_image(&set.shadow_blur);
        for img in &set.bloom_down {
            self.destroy_image(img);
        }
        for img in &set.bloom_up {
            self.destroy_image(img);
        }
        self.destroy_image(&set.dof_half);
    }

    /// Captures the active 3D perspective camera projection, live sun light direction (`REG_LIGHTS`),
    /// and opaque translated-vertex draws (both vertex-only and vertex+geometry shaders) for the
    /// 2048x2048 3D shadow map pass.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn record_shadow_draw(
        &mut self,
        is_first_3d_draw: bool,
        vertex_module: Option<vk::ShaderModule>,
        has_geom_shader: bool,
        is_lit: bool,
        sun: Option<([f32; 3], [f32; 3])>,
        opaque: bool,
        alpha_tested: bool,
        cull: vk::CullModeFlags,
        inputs: (u64, u64),
        index_offset: u64,
        index_count: u32,
    ) {
        let cfg = crate::post_fx_config();
        if !cfg.shadows_active() && !cfg.pbr_active() {
            return;
        }
        if is_first_3d_draw {
            self.post_fx.shadow_frame.clear_for_next_frame();
        }
        if opaque && !is_lit && index_count >= 6 {
            self.post_fx.shadow_frame.unlit_opaque_verts = self
                .post_fx
                .shadow_frame
                .unlit_opaque_verts
                .saturating_add(index_count);
        }
        // Only opaque lit geometry defines the real directional sun (never let translucent
        // glass, crystals, or additive particles hijack the sun vector!).
        if let Some((dir, color)) = sun {
            if opaque && is_lit && index_count >= 36 {
                let diff_luma = 0.2126 * color[0] + 0.7152 * color[1] + 0.0722 * color[2];
                if let Some(first) = self.post_fx.shadow_frame.first_lit_dir {
                    let d = dot3(first, dir).clamp(-1.0, 1.0);
                    if d < self.post_fx.shadow_frame.sun_min_dot {
                        self.post_fx.shadow_frame.sun_min_dot = d;
                    }
                } else {
                    self.post_fx.shadow_frame.first_lit_dir = Some(dir);
                    self.post_fx.shadow_frame.sun_min_dot = 1.0;
                }
                if index_count >= self.post_fx.shadow_frame.dominant_lit_verts {
                    self.post_fx.shadow_frame.dominant_lit_verts = index_count;
                    self.post_fx.shadow_frame.dominant_lit_dir = Some(dir);
                    self.post_fx.shadow_frame.dominant_lit_diff = diff_luma;
                }
                self.post_fx.shadow_frame.sun_dir = Some(dir);
                self.post_fx.shadow_frame.sun_color = color;
            } else if self.post_fx.shadow_frame.sun_dir.is_none() {
                self.post_fx.shadow_frame.sun_dir = Some(dir);
                self.post_fx.shadow_frame.sun_color = color;
            }
        }
        let _ = has_geom_shader;
        // Note: `Block::staged_at` swaps `words` into `last`, and a cache hit keeps `words == last`,
        // so `self.shading.last` ALWAYS holds the current draw's exact staged shading words!
        if self.shading.last.len() < SHADING_WORDS {
            return;
        }
        let Some((proj_slot, wzyx, proj)) = detect_proj_matrix(&self.shading.last) else {
            return;
        };
        let accept_proj = match self.post_fx.shadow_frame.camera_proj {
            None => true,
            Some(_) => is_lit && !self.post_fx.shadow_frame.camera_proj_from_lit,
        };
        if accept_proj {
            if self.post_fx.shadow_frame.camera_proj.is_some()
                && !proj_matrices_match(
                    self.post_fx.shadow_frame.camera_proj.as_ref().unwrap(),
                    &proj,
                )
            {
                // Upgraded from an early unlit/backdrop matrix to the main lit world camera!
                self.post_fx.shadow_frame.casters.clear();
                self.post_fx.shadow_frame.alpha_tested_count = 0;
            }
            self.post_fx.shadow_frame.camera_proj = Some(proj);
            self.post_fx.shadow_frame.camera_proj_from_lit = is_lit;
            self.post_fx.shadow_frame.camera_proj_slot = proj_slot;
            self.post_fx.shadow_frame.camera_proj_wzyx = wzyx;
        }
        if !cfg.shadow_map_active() || !opaque || index_count < 6 {
            return;
        }
        let Some(vertex_module) = vertex_module else {
            return;
        };
        let Some(cam_proj) = self.post_fx.shadow_frame.camera_proj else {
            return;
        };
        if !proj_matrices_match(&cam_proj, &proj) {
            return;
        }
        if self.post_fx.shadow_frame.casters.len() >= MAX_SHADOW_CASTERS {
            return;
        }
        if self.post_fx.shadow_frame.caster_batch != self.batch {
            self.post_fx.shadow_frame.casters.clear();
            self.post_fx.shadow_frame.alpha_tested_count = 0;
            self.post_fx.shadow_frame.caster_batch = self.batch;
        }
        if alpha_tested {
            self.post_fx.shadow_frame.alpha_tested_count += 1;
        }
        self.post_fx.shadow_frame.casters.push(ShadowCaster {
            vertex_module,
            proj_slot,
            wzyx,
            shading_words: self.shading.last.clone(),
            inputs_offset: inputs.0,
            inputs_size: inputs.1,
            index_offset,
            index_count,
            alpha_tested,
            cull,
            is_lit,
        });
    }

    fn ensure_post_fx_pipelines(&mut self) -> Result<(), String> {
        if self.post_fx.pipelines.is_some() {
            return Ok(());
        }
        use vk::DescriptorType as DT;
        let autofocus = self.compute(
            POST_FX_AUTOFOCUS_SPIRV,
            &[DT::SAMPLED_IMAGE, DT::SAMPLED_IMAGE, DT::SAMPLER, DT::STORAGE_BUFFER],
            24,
        )?;
        let gtao = self.compute(
            POST_FX_GTAO_SPIRV,
            &[
                DT::SAMPLED_IMAGE,
                DT::SAMPLER,
                DT::STORAGE_IMAGE,
                DT::SAMPLED_IMAGE,
                DT::SAMPLER,
                DT::STORAGE_IMAGE,
            ],
            40,
        )?;
        let shadows = self.compute(
            POST_FX_SHADOWS_SPIRV,
            &[
                DT::SAMPLED_IMAGE,
                DT::SAMPLED_IMAGE,
                DT::SAMPLER,
                DT::UNIFORM_BUFFER,
                DT::STORAGE_IMAGE,
            ],
            0,
        )?;
        let bilateral = self.compute(
            POST_FX_BILATERAL_SPIRV,
            &[DT::SAMPLED_IMAGE, DT::SAMPLER, DT::STORAGE_IMAGE],
            16,
        )?;
        let ssgi_blur = self.compute(
            POST_FX_SSGI_BLUR_SPIRV,
            &[DT::SAMPLED_IMAGE, DT::SAMPLED_IMAGE, DT::SAMPLER, DT::STORAGE_IMAGE],
            16,
        )?;
        let bloom = self.compute(
            POST_FX_BLOOM_SPIRV,
            &[DT::SAMPLED_IMAGE, DT::SAMPLED_IMAGE, DT::SAMPLER, DT::STORAGE_IMAGE],
            32,
        )?;
        let dof = self.compute(
            POST_FX_DOF_SPIRV,
            &[
                DT::SAMPLED_IMAGE,
                DT::SAMPLED_IMAGE,
                DT::SAMPLER,
                DT::SAMPLER,
                DT::STORAGE_BUFFER,
                DT::STORAGE_IMAGE,
            ],
            40,
        )?;
        let composite = self.compute(
            POST_FX_COMPOSITE_SPIRV,
            &[
                DT::SAMPLED_IMAGE,
                DT::SAMPLED_IMAGE,
                DT::SAMPLED_IMAGE,
                DT::SAMPLED_IMAGE,
                DT::SAMPLED_IMAGE,
                DT::SAMPLED_IMAGE,
                DT::SAMPLER,
                DT::SAMPLER,
                DT::STORAGE_BUFFER,
                DT::STORAGE_IMAGE,
                DT::SAMPLED_IMAGE,
            ],
            56,
        )?;
        self.post_fx.pipelines = Some(PostFxPipelines {
            autofocus,
            gtao,
            shadows,
            bilateral,
            ssgi_blur,
            bloom,
            dof,
            composite,
        });
        Ok(())
    }

    fn ensure_post_fx_state_buf(&mut self) -> Result<vk::Buffer, String> {
        if let Some(buf) = &self.post_fx.state_buf {
            return Ok(buf.buffer);
        }
        let buf = self.buffer(
            STATE_BUFFER_BYTES,
            vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
            false,
        )?;
        let handle = buf.buffer;
        // Zero-initialize `state.initialized = 0` so the very first frame snaps cleanly.
        // SAFETY: `self.commands` is recording outside rendering; `buf` is 64 bytes.
        unsafe {
            self.device.cmd_fill_buffer(self.commands, handle, 0, STATE_BUFFER_BYTES, 0);
        }
        self.post_fx_compute_barrier();
        self.post_fx.state_buf = Some(buf);
        Ok(handle)
    }

    fn ensure_shadow_ubo(&mut self) -> Result<vk::Buffer, String> {
        if let Some(buf) = &self.post_fx.shadow_ubo {
            return Ok(buf.buffer);
        }
        let buf = self.buffer(
            SHADOW_UBO_BYTES,
            vk::BufferUsageFlags::UNIFORM_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
            false,
        )?;
        let handle = buf.buffer;
        self.post_fx.shadow_ubo = Some(buf);
        Ok(handle)
    }

    fn ensure_shadow_map(&mut self) -> Result<vk::ImageView, String> {
        if let Some(img) = &self.post_fx.shadow_map {
            return Ok(img.view);
        }
        let img = self.image(
            SHADOW_MAP_RES,
            SHADOW_MAP_RES,
            vk::Format::D32_SFLOAT,
            vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::DEPTH,
        )?;
        let view = img.view;
        self.post_fx.shadow_map = Some(img);
        Ok(view)
    }

    fn ensure_shadow_pipeline(&mut self, vertex_module: vk::ShaderModule) -> Result<vk::Pipeline, String> {
        if let Some(&pipeline) = self.post_fx.shadow_pipelines.get(&vertex_module) {
            return Ok(pipeline);
        }
        let stages = [vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(vertex_module)
            .name(c"main")];
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
        let assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
            .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
        let viewport = vk::PipelineViewportStateCreateInfo::default()
            .viewport_count(1)
            .scissor_count(1);
        let rasterization = vk::PipelineRasterizationStateCreateInfo::default()
            .depth_clamp_enable(false)
            .polygon_mode(vk::PolygonMode::FILL)
            .cull_mode(vk::CullModeFlags::NONE)
            .front_face(vk::FrontFace::CLOCKWISE)
            .depth_bias_enable(true)
            .depth_bias_constant_factor(2.5)
            .depth_bias_slope_factor(4.0)
            .line_width(1.0);
        let multisample = vk::PipelineMultisampleStateCreateInfo::default()
            .rasterization_samples(vk::SampleCountFlags::TYPE_1);
        let depth_stencil = vk::PipelineDepthStencilStateCreateInfo::default()
            .depth_test_enable(true)
            .depth_write_enable(true)
            .depth_compare_op(vk::CompareOp::LESS);
        let blend = vk::PipelineColorBlendStateCreateInfo::default();
        let dynamic_states = [
            vk::DynamicState::VIEWPORT,
            vk::DynamicState::SCISSOR,
            vk::DynamicState::CULL_MODE,
        ];
        let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);
        let mut rendering = vk::PipelineRenderingCreateInfo::default()
            .depth_attachment_format(vk::Format::D32_SFLOAT);
        let info = vk::GraphicsPipelineCreateInfo::default()
            .stages(&stages)
            .vertex_input_state(&vertex_input)
            .input_assembly_state(&assembly)
            .viewport_state(&viewport)
            .rasterization_state(&rasterization)
            .multisample_state(&multisample)
            .depth_stencil_state(&depth_stencil)
            .color_blend_state(&blend)
            .dynamic_state(&dynamic)
            .layout(self.layout)
            .push_next(&mut rendering);
        // SAFETY: `vertex_module` is a live translated vertex shader whose inputs/uniforms live
        // in `self.layout` (bindings 7 & 8), and `D32_SFLOAT` depth-only rendering is mandatory.
        let pipeline = unsafe {
            self.device
                .create_graphics_pipelines(self.pipeline_cache, &[info], None)
                .map_err(|(_, e)| vk_error("create a 3D shadow-map pipeline")(e))?[0]
        };
        self.post_fx.shadow_pipelines.insert(vertex_module, pipeline);
        Ok(pipeline)
    }

    /// Flushes any captured 3D shadow casters into the 2048x2048 shadow map right before
    /// `Hardware::submit()` swaps `self.ring`. This ensures Land Battle frames (which perform
    /// mid-frame surface write-backs before mirrored HUD/portraits) never lose their casters!
    pub(super) fn flush_shadow_map_before_submit(&mut self) {
        let cfg = crate::post_fx_config();
        if !cfg.shadow_map_active()
            || !self.recording
            || self.post_fx.shadow_frame.caster_batch != self.batch
            || self.post_fx.shadow_frame.casters.is_empty()
        {
            return;
        }
        let scene_mode = crate::post_fx_scene_mode();
        if scene_mode == crate::PostFxSceneMode::Menu2d {
            return;
        }
        let Some(proj) = self.post_fx.shadow_frame.camera_proj else {
            return;
        };
        let now_indoor = self.post_fx.shadow_frame.is_indoor_baked(scene_mode)
            || (self.post_fx.shadow_frame.dominant_lit_dir.is_none()
                && self.post_fx.shadow_frame.last_indoor_baked
                && scene_mode == crate::PostFxSceneMode::LandBattle);
        // If an early staging-ring flush pre-rendered 1-2 draws before the room's UNLIT
        // architecture arrived, upgrade cleanly to indoor overhead mode once detected!
        let upgraded_to_indoor = now_indoor
            && self.post_fx.shadow_frame.prerendered_mats.is_some()
            && !self.post_fx.shadow_frame.prerendered_indoor;
        if upgraded_to_indoor {
            self.post_fx.shadow_frame.prerendered_mats = None;
            self.post_fx.shadow_frame.prerendered_sun_dir = None;
            self.post_fx.shadow_frame.prerendered_casters = 0;
            self.post_fx.shadow_frame.prerendered_indoor = false;
        }
        let (sun_dir, is_indoor) = match self.post_fx.shadow_frame.prerendered_sun_dir {
            Some(dir) if self.post_fx.shadow_frame.prerendered_mats.is_some() => {
                (dir, self.post_fx.shadow_frame.prerendered_indoor)
            }
            _ if now_indoor => (normalize3([0.0, 0.96, 0.26]), true),
            _ => self.post_fx.shadow_frame.resolve_shadow_light(scene_mode),
        };
        let (mats, clear_first) = match self.post_fx.shadow_frame.prerendered_mats {
            Some(existing) => (existing, false),
            None => match build_shadow_matrices(&proj, sun_dir, scene_mode, is_indoor) {
                Some(m) => (m, true),
                None => return,
            },
        };
        match self.render_shadow_map(&mats.shadow_shader, clear_first, is_indoor) {
            Ok(Some((_, count))) if count > 0 => {
                self.post_fx.shadow_frame.prerendered_mats = Some(mats);
                self.post_fx.shadow_frame.prerendered_sun_dir = Some(sun_dir);
                self.post_fx.shadow_frame.prerendered_indoor = is_indoor;
                self.post_fx.shadow_frame.prerendered_casters =
                    self.post_fx.shadow_frame.prerendered_casters.saturating_add(count);
            }
            _ => {}
        }
    }

    /// Renders all captured opaque 3D casters of the current batch into the 2048x2048 `D32_SFLOAT`
    /// shadow map by patching ONLY their 4-row projection matrix & viewport in `SHADING_WORDS`
    /// while reusing KIU's own translated skeletal/skinning vertex shaders verbatim!
    fn render_shadow_map(
        &mut self,
        shadow_shader: &[[f32; 4]; 4],
        clear_first: bool,
        lit_only: bool,
    ) -> Result<Option<(vk::ImageView, usize)>, String> {
        if self.post_fx.shadow_frame.caster_batch != self.batch
            || self.post_fx.shadow_frame.casters.is_empty()
        {
            return Ok(None);
        }
        let shadow_view = self.ensure_shadow_map()?;

        // Drain casters so each captured draw is rasterized into `shadow_map` at most once.
        let casters = std::mem::take(&mut self.post_fx.shadow_frame.casters);
        let mut prepared: Vec<(vk::Pipeline, vk::CullModeFlags, u64, u64, u64, u64, u64, u32)> =
            Vec::with_capacity(casters.len());

        let align = self.storage_alignment.max(self.uniform_alignment);
        let shadow_vp = [
            0.0f32.to_bits(),
            0.0f32.to_bits(),
            (SHADOW_MAP_RES as f32).to_bits(),
            (SHADOW_MAP_RES as f32).to_bits(),
        ];

        for caster in &casters {
            // In enclosed baked-light indoor rooms, cast shadows strictly from dynamic LIT
            // actors/props (Pit, enemies, pillars, props) — NEVER from UNLIT static room shells
            // (walls/ceilings/archways), eliminating phantom wall-shadow sheets across baked floors!
            if lit_only && !caster.is_lit {
                continue;
            }
            // Note: NintendoWare `nw::gfx` leaves `REG_ALPHA_TEST` enabled on solid opaque
            // character meshes (Pit's body, tunic, wings, enemies). Translucent FX/particles
            // are already excluded by `blend.is_none()` at capture time!
            let _ = caster.alpha_tested;
            let ubo_size = (caster.shading_words.len() * 4) as u64;
            // Check ring room conservatively before staging so we NEVER overflow `self.ring`.
            let next_off = self.used.next_multiple_of(align);
            if next_off + ubo_size + 4096 > self.ring.size {
                break;
            }
            let pipeline = match self.ensure_shadow_pipeline(caster.vertex_module) {
                Ok(p) => p,
                Err(_) => continue,
            };
            let ubo_off = match self.stage(ubo_size, align) {
                Ok(off) => off,
                Err(_) => break,
            };
            let mut words = caster.shading_words.clone();
            let base = caster.proj_slot * 4;
            if base + 16 <= words.len() {
                for r in 0..4 {
                    if caster.wzyx {
                        words[base + r * 4] = shadow_shader[r][3].to_bits();
                        words[base + r * 4 + 1] = shadow_shader[r][2].to_bits();
                        words[base + r * 4 + 2] = shadow_shader[r][1].to_bits();
                        words[base + r * 4 + 3] = shadow_shader[r][0].to_bits();
                    } else {
                        for c in 0..4 {
                            words[base + r * 4 + c] = shadow_shader[r][c].to_bits();
                        }
                    }
                }
            }
            if SHADING_VIEWPORT_WORD + 4 <= words.len() {
                words[SHADING_VIEWPORT_WORD..SHADING_VIEWPORT_WORD + 4].copy_from_slice(&shadow_vp);
            }
            #[cfg(target_endian = "little")]
            {
                // SAFETY: `ubo_off..ubo_off + ubo_size` was just staged inside `self.ring`.
                unsafe {
                    std::ptr::copy_nonoverlapping(
                        words.as_ptr() as *const u8,
                        self.ring(ubo_off, ubo_size).as_mut_ptr(),
                        ubo_size as usize,
                    );
                }
            }
            #[cfg(not(target_endian = "little"))]
            for (out, word) in self
                .ring(ubo_off, ubo_size)
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(&words)
            {
                *out = word.to_le_bytes();
            }
            prepared.push((
                pipeline,
                caster.cull,
                ubo_off,
                ubo_size,
                caster.inputs_offset,
                caster.inputs_size,
                caster.index_offset,
                caster.index_count,
            ));
        }
        if prepared.is_empty() {
            return Ok(None);
        }

        // Wait for any previous frame's compute read of `shadow_map` before clearing & writing depth.
        let pre_barrier = [vk::MemoryBarrier2::default()
            .src_stage_mask(
                vk::PipelineStageFlags2::COMPUTE_SHADER
                    | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS,
            )
            .src_access_mask(
                vk::AccessFlags2::SHADER_READ | vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE,
            )
            .dst_stage_mask(
                vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
                    | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS,
            )
            .dst_access_mask(
                vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_READ
                    | vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE,
            )];
        unsafe {
            self.cmd_pipeline_barrier2(&vk::DependencyInfo::default().memory_barriers(&pre_barrier));
        }

        let area = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: vk::Extent2D {
                width: SHADOW_MAP_RES,
                height: SHADOW_MAP_RES,
            },
        };
        let load_op = if clear_first {
            vk::AttachmentLoadOp::CLEAR
        } else {
            vk::AttachmentLoadOp::LOAD
        };
        let depth_attachment = vk::RenderingAttachmentInfo::default()
            .image_view(shadow_view)
            .image_layout(vk::ImageLayout::GENERAL)
            .load_op(load_op)
            .store_op(vk::AttachmentStoreOp::STORE)
            .clear_value(vk::ClearValue {
                depth_stencil: vk::ClearDepthStencilValue {
                    depth: 1.0,
                    stencil: 0,
                },
            });
        let rendering_info = vk::RenderingInfo::default()
            .render_area(area)
            .layer_count(1)
            .depth_attachment(&depth_attachment);

        let viewport = [vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: SHADOW_MAP_RES as f32,
            height: SHADOW_MAP_RES as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        }];
        let scissor = [area];
        let ring_buf = self.ring.buffer;
        let commands = self.commands;

        // SAFETY: recording outside rendering; `shadow_view` is `D32_SFLOAT` in `GENERAL` layout;
        // every prepared caster's inputs/indices/UBOs live in `ring_buf` for the active batch.
        unsafe {
            self.cmd_begin_rendering(&rendering_info);
            self.device.cmd_set_viewport(commands, 0, &viewport);
            self.device.cmd_set_scissor(commands, 0, &scissor);
            self.device
                .cmd_bind_index_buffer(commands, ring_buf, 0, vk::IndexType::UINT32);

            let mut bound_pipe = vk::Pipeline::null();
            let mut bound_cull: Option<vk::CullModeFlags> = None;
            for &(pipeline, cull, ubo_off, ubo_size, inputs_off, inputs_size, index_off, index_count) in &prepared {
                if pipeline != bound_pipe {
                    self.device
                        .cmd_bind_pipeline(commands, vk::PipelineBindPoint::GRAPHICS, pipeline);
                    bound_pipe = pipeline;
                }
                if bound_cull != Some(cull) {
                    match &self.extended_dynamic_state {
                        Some(eds) => eds.cmd_set_cull_mode(commands, cull),
                        None => self.device.cmd_set_cull_mode(commands, cull),
                    }
                    bound_cull = Some(cull);
                }
                let inputs_info = [vk::DescriptorBufferInfo::default()
                    .buffer(ring_buf)
                    .offset(inputs_off)
                    .range(inputs_size)];
                let shading_info = [vk::DescriptorBufferInfo::default()
                    .buffer(ring_buf)
                    .offset(ubo_off)
                    .range(ubo_size)];
                let writes = [
                    vk::WriteDescriptorSet::default()
                        .dst_binding(7)
                        .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                        .buffer_info(&inputs_info),
                    vk::WriteDescriptorSet::default()
                        .dst_binding(8)
                        .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                        .buffer_info(&shading_info),
                ];
                if self
                    .push
                    .push_or_bind(
                        &self.device,
                        commands,
                        vk::PipelineBindPoint::GRAPHICS,
                        self.layout,
                        self.set_layout,
                        &writes,
                    )
                    .is_ok()
                {
                    debug_assert_eq!(index_off % 4, 0);
                    self.device
                        .cmd_draw_indexed(commands, index_count, 1, (index_off / 4) as u32, 0, 0);
                }
            }
            self.cmd_end_rendering();
        }
        self.reset_command_state();
        self.unfenced = true;

        // Wait for depth attachment writes before compute sampling `shadow_map`.
        let post_barrier = [vk::MemoryBarrier2::default()
            .src_stage_mask(
                vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
                    | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS,
            )
            .src_access_mask(vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
            .dst_access_mask(vk::AccessFlags2::SHADER_READ)];
        unsafe {
            self.cmd_pipeline_barrier2(&vk::DependencyInfo::default().memory_barriers(&post_barrier));
        }

        Ok(Some((shadow_view, prepared.len())))
    }

    fn ensure_post_fx_targets(&mut self, width: u32, height: u32) -> Result<usize, String> {
        if let Some(idx) = self
            .post_fx
            .targets
            .iter()
            .position(|t| t.width == width && t.height == height)
        {
            return Ok(idx);
        }
        // Keep at most 2 resolutions cached (real scale + optional mixed twin scale).
        // When user changes internal resolution live, flush & wait cleanly before destroying old targets.
        if self.post_fx.targets.len() >= 2 {
            self.end_rendering();
            self.submit()?;
            self.wait()?;
            let old = self.post_fx.targets.remove(0);
            self.destroy_post_fx_target_set(&old);
            self.begin()?;
        }

        let half_w = (width / 2).max(16);
        let half_h = (height / 2).max(16);
        let hdr_usage = vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::SAMPLED;
        let copy_usage = vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED;

        let scene_copy = self.image(width, height, COLOR_FORMAT, copy_usage, vk::ImageAspectFlags::COLOR)?;
        let ao_raw = self.image(half_w, half_h, HDR_FORMAT, hdr_usage, vk::ImageAspectFlags::COLOR)?;
        let ao_temp = self.image(half_w, half_h, HDR_FORMAT, hdr_usage, vk::ImageAspectFlags::COLOR)?;
        let ao_blur = self.image(half_w, half_h, HDR_FORMAT, hdr_usage, vk::ImageAspectFlags::COLOR)?;
        let ssgi_raw = self.image(half_w, half_h, HDR_FORMAT, hdr_usage, vk::ImageAspectFlags::COLOR)?;
        let ssgi_temp = self.image(half_w, half_h, HDR_FORMAT, hdr_usage, vk::ImageAspectFlags::COLOR)?;
        let ssgi_blur = self.image(half_w, half_h, HDR_FORMAT, hdr_usage, vk::ImageAspectFlags::COLOR)?;
        let shadow_raw = self.image(half_w, half_h, HDR_FORMAT, hdr_usage, vk::ImageAspectFlags::COLOR)?;
        let shadow_temp = self.image(half_w, half_h, HDR_FORMAT, hdr_usage, vk::ImageAspectFlags::COLOR)?;
        let shadow_blur = self.image(half_w, half_h, HDR_FORMAT, hdr_usage, vk::ImageAspectFlags::COLOR)?;
        let dof_half = self.image(half_w, half_h, HDR_FORMAT, hdr_usage, vk::ImageAspectFlags::COLOR)?;

        let mut bloom_down_sizes = [(0u32, 0u32); 5];
        let mut bw = half_w;
        let mut bh = half_h;
        for slot in &mut bloom_down_sizes {
            *slot = (bw, bh);
            bw = (bw / 2).max(4);
            bh = (bh / 2).max(4);
        }
        let bloom_down = [
            self.image(bloom_down_sizes[0].0, bloom_down_sizes[0].1, HDR_FORMAT, hdr_usage, vk::ImageAspectFlags::COLOR)?,
            self.image(bloom_down_sizes[1].0, bloom_down_sizes[1].1, HDR_FORMAT, hdr_usage, vk::ImageAspectFlags::COLOR)?,
            self.image(bloom_down_sizes[2].0, bloom_down_sizes[2].1, HDR_FORMAT, hdr_usage, vk::ImageAspectFlags::COLOR)?,
            self.image(bloom_down_sizes[3].0, bloom_down_sizes[3].1, HDR_FORMAT, hdr_usage, vk::ImageAspectFlags::COLOR)?,
            self.image(bloom_down_sizes[4].0, bloom_down_sizes[4].1, HDR_FORMAT, hdr_usage, vk::ImageAspectFlags::COLOR)?,
        ];
        let bloom_up = [
            self.image(bloom_down_sizes[0].0, bloom_down_sizes[0].1, HDR_FORMAT, hdr_usage, vk::ImageAspectFlags::COLOR)?,
            self.image(bloom_down_sizes[1].0, bloom_down_sizes[1].1, HDR_FORMAT, hdr_usage, vk::ImageAspectFlags::COLOR)?,
            self.image(bloom_down_sizes[2].0, bloom_down_sizes[2].1, HDR_FORMAT, hdr_usage, vk::ImageAspectFlags::COLOR)?,
            self.image(bloom_down_sizes[3].0, bloom_down_sizes[3].1, HDR_FORMAT, hdr_usage, vk::ImageAspectFlags::COLOR)?,
        ];

        self.post_fx.targets.push(PostFxTargetSet {
            width,
            height,
            scene_copy,
            ao_raw,
            ao_temp,
            ao_blur,
            ssgi_raw,
            ssgi_temp,
            ssgi_blur,
            shadow_raw,
            shadow_temp,
            shadow_blur,
            bloom_down,
            bloom_down_sizes,
            bloom_up,
            dof_half,
            half_size: (half_w, half_h),
        });
        Ok(self.post_fx.targets.len() - 1)
    }

    fn post_fx_compute_barrier(&mut self) {
        let barrier = [vk::MemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER | vk::PipelineStageFlags2::TRANSFER)
            .src_access_mask(vk::AccessFlags2::SHADER_WRITE | vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER | vk::PipelineStageFlags2::TRANSFER)
            .dst_access_mask(
                vk::AccessFlags2::SHADER_READ
                    | vk::AccessFlags2::SHADER_WRITE
                    | vk::AccessFlags2::TRANSFER_READ
                    | vk::AccessFlags2::TRANSFER_WRITE,
            )];
        // SAFETY: recording outside a render pass.
        unsafe {
            self.cmd_pipeline_barrier2(&vk::DependencyInfo::default().memory_barriers(&barrier));
        }
    }

    /// Returns whether a surface is a top-screen tiled 3D color target (exact `240x400` or
    /// power-of-two padded such as KIU's `256x512`, excluding bottom `240x320` & small bloom targets).
    #[inline]
    pub(super) fn is_top_3d_surface(s: &super::Surface) -> bool {
        s.tiled && (240..=256).contains(&s.width) && (400..=512).contains(&s.height)
    }

    /// Public entry called right before mirrored Battle HUD / subtitles (`ensure_portraits_on_eye`)
    /// so every mirrored portrait, subtitle, power card, and counter composites ON TOP of post-processed 3D.
    pub(crate) fn apply_post_fx_for_addr(&mut self, color_addr: u32) -> Result<(), String> {
        let cfg = crate::post_fx_config();
        if !cfg.any_post_fx_pass() {
            return Ok(());
        }
        let Some(index) = self.surfaces.iter().position(|s| {
            s.addr <= color_addr
                && color_addr < s.addr.saturating_add(s.size())
                && Self::is_top_3d_surface(s)
                && s.depth_3d_draws >= 6
                && !s.post_fx_applied
                && s.paired_depth.is_some()
        }) else {
            return Ok(());
        };
        self.apply_post_fx_surface(index, false, "portraits")?;
        // In 60 FPS frame-interpolation mode (`twins && !replay_mode`), `apply_post_fx_surface`
        // flushes all 3D `twin_draws` via `end_rendering()` and marks `post_fx_applied = true`
        // so `display_transfer` will not run Post-FX again. Apply the matching Post-FX pass to
        // the twinned 3D surface right here BEFORE HUD/portraits draw onto it, eliminating the
        // 30 Hz alternation between post-processed real frames and raw un-tonemapped twin frames!
        if !self.replay_mode && self.twins && self.surfaces[index].twinned {
            self.apply_post_fx_surface(index, true, "portraits_twin")?;
        }
        Ok(())
    }

    /// Runs 3D Post-FX on a top-screen surface (`240x400` tiled) if it has accumulated
    /// real 3D draws and has not already been post-processed this frame.
    pub(super) fn apply_post_fx_surface(
        &mut self,
        color_idx: usize,
        twin: bool,
        trigger: &'static str,
    ) -> Result<(), String> {
        let cfg = crate::post_fx_config();
        if !cfg.any_post_fx_pass() {
            return Ok(());
        }
        let scene_mode = crate::post_fx_scene_mode();
        if scene_mode == crate::PostFxSceneMode::Menu2d {
            return Ok(());
        }
        let Some((depth_idx, depth_map, reversed_depth)) = self.surfaces[color_idx].paired_depth else {
            return Ok(());
        };
        if depth_idx >= self.surfaces.len() {
            return Ok(());
        }
        if !twin {
            if self.surfaces[color_idx].post_fx_applied || self.surfaces[color_idx].depth_3d_draws < 6 {
                return Ok(());
            }
            self.surfaces[color_idx].post_fx_applied = true;
            let shadow_snap = self.run_post_fx_explicit(
                color_idx,
                depth_idx,
                depth_map,
                reversed_depth,
                false,
                trigger,
                None,
            )?;
            self.post_fx.shadow_frame.last_rendered = shadow_snap;
            // Record matching replay op when arbitrary-t frame interpolation is building a frame tape,
            // capturing the exact real-frame shadow snapshot so replay frames never lose 3D shadows!
            if self.replay_mode && self.twins && !self.replay_slots[self.replay_build].overflowed {
                if self.replay_slots[self.replay_build].is_twinned(color_idx)
                    && !self.replay_slots[self.replay_build].is_twinned(depth_idx)
                {
                    let _ = self.replay_ensure_twin(depth_idx);
                }
                let slot = &mut self.replay_slots[self.replay_build];
                if slot.is_twinned(color_idx) && slot.is_twinned(depth_idx) {
                    slot.ops.push(ReplayOp::PostFx {
                        color: color_idx,
                        depth: depth_idx,
                        depth_map,
                        reversed_depth,
                        shadow: shadow_snap,
                    });
                    slot.bump_gen(color_idx);
                }
            }
            return Ok(());
        }
        if !self.surfaces[depth_idx].twinned {
            self.make_twin(depth_idx)?;
        }
        let shadow_snap = self.post_fx.shadow_frame.last_rendered;
        let _ = self.run_post_fx_explicit(
            color_idx,
            depth_idx,
            depth_map,
            reversed_depth,
            true,
            trigger,
            shadow_snap,
        )?;
        Ok(())
    }

    /// Executes the full multi-pass Vulkan shadow + compute Post-FX pipeline directly on
    /// `(color_idx, depth_idx)` (either real or twin image).
    pub(super) fn run_post_fx_explicit(
        &mut self,
        color_idx: usize,
        depth_idx: usize,
        depth_map: DepthMap,
        reversed_depth: bool,
        twin: bool,
        trigger: &'static str,
        shadow_override: Option<ShadowReplaySnapshot>,
    ) -> Result<Option<ShadowReplaySnapshot>, String> {
        let cfg = crate::post_fx_config();
        if !cfg.any_post_fx_pass() {
            return Ok(None);
        }
        let scene_mode = crate::post_fx_scene_mode();
        if scene_mode == crate::PostFxSceneMode::Menu2d {
            return Ok(None);
        }

        let (surf_w, surf_h, width, height, color_image, color_view) = {
            let s = &self.surfaces[color_idx];
            let scale = if twin { s.twin_scale } else { s.scale };
            let img = if twin {
                match &s.twin {
                    Some(t) => t,
                    None => return Ok(None),
                }
            } else {
                &s.image
            };
            // On padded power-of-two VRAM surfaces (like KIU's 256x512), the visible 240x400
            // top screen sits at `(0..240*scale, 0..400*scale)` in bottom-up Vulkan image coords.
            let active_w = s.width.min(240) * scale;
            let active_h = s.height.min(400) * scale;
            (s.width * scale, s.height * scale, active_w, active_h, img.image, img.view)
        };
        if width < 64 || height < 64 {
            return Ok(None);
        }

        let (depth_view, clear_depth, depth_uv_scale) = {
            let ds = &self.surfaces[depth_idx];
            let d_scale = if twin { ds.twin_scale } else { ds.scale };
            let d_surf_w = ds.width * d_scale;
            let d_surf_h = ds.height * d_scale;
            if d_surf_w < width || d_surf_h < height || d_surf_w != surf_w || d_surf_h != surf_h {
                return Ok(None);
            }
            let d_img = if twin {
                match &ds.twin {
                    Some(t) => t,
                    None => return Ok(None),
                }
            } else {
                &ds.image
            };
            let Some((dv, _)) = d_img.depth_views else {
                return Ok(None);
            };
            let uv_scale = [width as f32 / d_surf_w as f32, height as f32 / d_surf_h as f32];
            (dv, ds.depth_clear_value, uv_scale)
        };

        self.begin()?;
        self.end_rendering();
        self.ensure_post_fx_pipelines()?;
        let target_idx = self.ensure_post_fx_targets(width, height)?;
        let state_buf = self.ensure_post_fx_state_buf()?;
        let linear_sampler = self.sampler(3, Wrap::ClampToEdge, Wrap::ClampToEdge, 0, 0)?;
        let nearest_sampler = self.default_sampler;

        let now = Instant::now();
        let dt = match self.post_fx.last_time.replace(now) {
            Some(prev) => now.saturating_duration_since(prev).as_secs_f32().clamp(0.004, 0.10),
            None => 1.0 / 60.0,
        };

        let depth_is_linear = depth_map.w_buffer && !hw_wbuffer();
        let z_target_active = crate::post_fx_z_target();
        let gtao_on = cfg.gtao_active();
        let bloom_on = cfg.bloom_active();
        let atmo_on = cfg.atmosphere_enabled && cfg.atmosphere_strength > 0.005;
        let dof_on = cfg.dof_active();
        let ssgi_on = cfg.ssgi_active();
        let need_ao_pass = gtao_on || atmo_on || ssgi_on;
        let top_aspect = crate::top_aspect();

        // Prepare Dual-Layer Dynamic Sun Shadows (Layer 1: 2048x2048 3D PCF Shadow Map,
        // Layer 2: Metric 3D Screen-Space Contact Shadows along exact live REG_LIGHTS sun vector).
        let want_shadows = cfg.shadows_active() && !depth_is_linear && !reversed_depth;
        let (camera_proj, sun_dir, is_indoor_baked, shadow_mats, rendered_casters, shadow_map_view, has_shadow_map) =
            if twin {
                if let Some(snap) = shadow_override.filter(|_| want_shadows) {
                    let reuse_sm = cfg.shadow_map_active()
                        && snap.has_shadow_map
                        && self.post_fx.shadow_map.is_some();
                    let sm_view = match (reuse_sm, &self.post_fx.shadow_map) {
                        (true, Some(img)) => img.view,
                        _ => self.blank.view,
                    };
                    (
                        Some(snap.camera_proj),
                        snap.sun_dir,
                        snap.is_indoor_baked,
                        Some(snap.mats),
                        0usize,
                        sm_view,
                        reuse_sm,
                    )
                } else {
                    let camera_proj = self.post_fx.shadow_frame.camera_proj;
                    let (sun_dir, is_indoor_baked) = self.post_fx.shadow_frame.resolve_shadow_light(scene_mode);
                    let shadow_mats = if want_shadows {
                        camera_proj.and_then(|p| build_shadow_matrices(&p, sun_dir, scene_mode, is_indoor_baked))
                    } else {
                        None
                    };
                    (camera_proj, sun_dir, is_indoor_baked, shadow_mats, 0usize, self.blank.view, false)
                }
            } else {
                let camera_proj = self.post_fx.shadow_frame.camera_proj;
                let prerendered = if want_shadows && cfg.shadow_map_active() {
                    self.post_fx.shadow_frame.prerendered_mats
                } else {
                    None
                };
                let (sun_dir, is_indoor_baked) = match self.post_fx.shadow_frame.prerendered_sun_dir {
                    Some(dir) if prerendered.is_some() => (dir, self.post_fx.shadow_frame.prerendered_indoor),
                    _ => self.post_fx.shadow_frame.resolve_shadow_light(scene_mode),
                };
                self.post_fx.shadow_frame.last_indoor_baked = is_indoor_baked;
                let shadow_mats = if want_shadows {
                    prerendered.or_else(|| {
                        camera_proj.and_then(|p| build_shadow_matrices(&p, sun_dir, scene_mode, is_indoor_baked))
                    })
                } else {
                    None
                };
                // Execute Layer 1 (2048x2048 3D Shadow Map) on the real frame when Full3d is active.
                // If Land Battle already pre-rendered casters before a mid-frame submit, reuse that
                // shadow map and append any newly captured casters from the current batch!
                let mut rendered_casters = if prerendered.is_some() {
                    self.post_fx.shadow_frame.prerendered_casters
                } else {
                    0
                };
                let mut shadow_map_view = match (prerendered.is_some(), &self.post_fx.shadow_map) {
                    (true, Some(img)) => img.view,
                    _ => self.blank.view,
                };
                let mut has_shadow_map =
                    prerendered.is_some() && rendered_casters > 0 && self.post_fx.shadow_map.is_some();
                if let Some(ref mats) = shadow_mats {
                    if cfg.shadow_map_active() {
                        match self.render_shadow_map(&mats.shadow_shader, !has_shadow_map, is_indoor_baked) {
                            Ok(Some((view, count))) => {
                                shadow_map_view = view;
                                rendered_casters = rendered_casters.saturating_add(count);
                                has_shadow_map = rendered_casters > 0;
                            }
                            Ok(None) => {}
                            Err(err) => {
                                log::warn!("3D shadow map pass skipped: {err}");
                            }
                        }
                    }
                }
                (
                    camera_proj,
                    sun_dir,
                    is_indoor_baked,
                    shadow_mats,
                    rendered_casters,
                    shadow_map_view,
                    has_shadow_map,
                )
            };
        let shadow_on = shadow_mats.is_some();
        let shadow_snapshot = match (camera_proj, shadow_mats) {
            (Some(camera_proj), Some(mats)) => Some(ShadowReplaySnapshot {
                camera_proj,
                mats,
                sun_dir,
                is_indoor_baked,
                has_shadow_map,
            }),
            _ => None,
        };
        let shadow_ubo = if shadow_on {
            Some(self.ensure_shadow_ubo()?)
        } else {
            None
        };

        static POSTFX_LOG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *POSTFX_LOG.get_or_init(|| std::env::var_os("ZAKURO_POSTFX_LOG").is_some()) {
            self.post_fx.diag_frames += 1;
            if self.post_fx.diag_frames <= 5 || self.post_fx.diag_frames % 120 == 0 {
                let (zn, zf, srad) = shadow_mats
                    .as_ref()
                    .map_or((0.0, 0.0, 0.0), |m| (m.z_near, m.z_far, m.shadow_radius));
                log::info!(
                    target: "zakuro_gpu::diag",
                    "post_fx frame {} trigger={} twin={} {}x{} draws={} mode={:?} indoor={} linear_d={} rev_d={} clear_d={:.3} gtao={} bloom={} atmo={} dof={:?} tm={:?} shadow={:?} sm_active={} casters={}/{} (at={}) slot={} sun=({:.2},{:.2},{:.2}) zn={:.2} zf={:.1} srad={:.1}",
                    self.post_fx.diag_frames,
                    trigger,
                    twin,
                    width,
                    height,
                    self.surfaces[color_idx].depth_3d_draws,
                    scene_mode,
                    is_indoor_baked,
                    depth_is_linear,
                    reversed_depth,
                    clear_depth,
                    gtao_on,
                    bloom_on,
                    atmo_on,
                    cfg.dof_mode,
                    cfg.tonemap,
                    cfg.shadow_mode,
                    has_shadow_map,
                    rendered_casters,
                    self.post_fx.shadow_frame.casters.len(),
                    self.post_fx.shadow_frame.alpha_tested_count,
                    self.post_fx.shadow_frame.camera_proj_slot,
                    sun_dir[0],
                    sun_dir[1],
                    sun_dir[2],
                    zn,
                    zf,
                    srad,
                );
            }
        }

        // Snapshot Vulkan handles from `PostFxTargetSet` and `PostFxPipelines` to avoid borrow conflicts.
        let (
            scene_copy_img,
            scene_copy_view,
            ao_raw_view,
            ao_temp_view,
            ao_blur_view,
            ssgi_raw_view,
            ssgi_temp_view,
            ssgi_blur_view,
            shadow_raw_view,
            shadow_temp_view,
            shadow_blur_view,
            bloom_down_views,
            bloom_down_sizes,
            bloom_up_views,
            dof_half_view,
            (half_w, half_h),
        ) = {
            let t = &self.post_fx.targets[target_idx];
            (
                t.scene_copy.image,
                t.scene_copy.view,
                t.ao_raw.view,
                t.ao_temp.view,
                t.ao_blur.view,
                t.ssgi_raw.view,
                t.ssgi_temp.view,
                t.ssgi_blur.view,
                t.shadow_raw.view,
                t.shadow_temp.view,
                t.shadow_blur.view,
                [
                    t.bloom_down[0].view,
                    t.bloom_down[1].view,
                    t.bloom_down[2].view,
                    t.bloom_down[3].view,
                    t.bloom_down[4].view,
                ],
                t.bloom_down_sizes,
                [
                    t.bloom_up[0].view,
                    t.bloom_up[1].view,
                    t.bloom_up[2].view,
                    t.bloom_up[3].view,
                ],
                t.dof_half.view,
                t.half_size,
            )
        };
        let (
            p_autofocus,
            p_gtao,
            p_shadows,
            p_bilateral,
            p_ssgi_blur,
            p_bloom,
            p_dof,
            p_composite,
        ) = {
            let p = self.post_fx.pipelines.as_ref().expect("ensured above");
            (
                (p.autofocus.layout, p.autofocus.set_layout, p.autofocus.pipeline),
                (p.gtao.layout, p.gtao.set_layout, p.gtao.pipeline),
                (p.shadows.layout, p.shadows.set_layout, p.shadows.pipeline),
                (p.bilateral.layout, p.bilateral.set_layout, p.bilateral.pipeline),
                (p.ssgi_blur.layout, p.ssgi_blur.set_layout, p.ssgi_blur.pipeline),
                (p.bloom.layout, p.bloom.set_layout, p.bloom.pipeline),
                (p.dof.layout, p.dof.set_layout, p.dof.pipeline),
                (p.composite.layout, p.composite.set_layout, p.composite.pipeline),
            )
        };

        // 0. Wait for 3D scene rendering + copy C.image -> scene_copy + upload ShadowParams UBO.
        self.barrier();
        let copy_region = [vk::ImageCopy::default()
            .src_subresource(
                vk::ImageSubresourceLayers::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .layer_count(1),
            )
            .dst_subresource(
                vk::ImageSubresourceLayers::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .layer_count(1),
            )
            .extent(vk::Extent3D { width, height, depth: 1 })];
        // SAFETY: both images are `width x height` RGBA8 in `GENERAL` layout, outside rendering.
        unsafe {
            self.device.cmd_copy_image(
                self.commands,
                color_image,
                vk::ImageLayout::GENERAL,
                scene_copy_img,
                vk::ImageLayout::GENERAL,
                &copy_region,
            );
        }
        if let (Some(ubo), Some(proj), Some(mats)) = (shadow_ubo, camera_proj, &shadow_mats) {
            let sh_flags = (depth_is_linear as u32)
                | ((reversed_depth as u32) << 1)
                | (1u32 << 2) // has_exact_proj
                | (1u32 << 3); // contact_on
            let eff_softness = if is_indoor_baked {
                (cfg.shadow_softness * 1.45).clamp(0.25, 2.5)
            } else {
                cfg.shadow_softness
            };
            let ubo_bytes = pack_shadow_ubo(
                &proj,
                &mats.inv_proj,
                &mats.shadow_sample,
                sun_dir,
                has_shadow_map,
                eff_softness,
                mats.z_near,
                mats.shadow_radius,
                mats.shadow_depth_half,
                (half_w, half_h),
                depth_uv_scale,
                sh_flags,
            );
            // SAFETY: outside rendering; `ubo` is 256 bytes with `TRANSFER_DST | UNIFORM_BUFFER`.
            unsafe {
                self.device.cmd_update_buffer(self.commands, ubo, 0, &ubo_bytes);
            }
        }
        self.post_fx_compute_barrier();

        let linear_samp_info = [vk::DescriptorImageInfo::default().sampler(linear_sampler)];
        let nearest_samp_info = [vk::DescriptorImageInfo::default().sampler(nearest_sampler)];
        let scene_info = [vk::DescriptorImageInfo::default()
            .image_view(scene_copy_view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let depth_info = [vk::DescriptorImageInfo::default()
            .image_view(depth_view)
            .image_layout(vk::ImageLayout::GENERAL)];
        let state_info = [vk::DescriptorBufferInfo::default()
            .buffer(state_buf)
            .offset(0)
            .range(STATE_BUFFER_BYTES)];

        // 1. Auto-Focus + Live Sky-Tint + 3D-Scene Detector (1x1x1 single invocation, < 0.005 ms).
        // Interpolated twin frames reuse the real frame's initialized state_buf verbatim so
        // focus distance, sky tint, and 3D validity never drift between even and odd frames.
        if !twin || !self.post_fx.state_initialized {
            let af_flags = (depth_is_linear as u32)
                | ((reversed_depth as u32) << 1)
                | ((z_target_active as u32) << 2);
            let pc = push_u32_bytes(&[
                scene_mode as u32,
                af_flags,
                clear_depth.to_bits(),
                dt.to_bits(),
                depth_uv_scale[0].to_bits(),
                depth_uv_scale[1].to_bits(),
            ]);
            let writes = [
                vk::WriteDescriptorSet::default()
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(&scene_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(&depth_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(2)
                    .descriptor_type(vk::DescriptorType::SAMPLER)
                    .image_info(&nearest_samp_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(3)
                    .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                    .buffer_info(&state_info),
            ];
            // SAFETY: descriptors & push constants match `post_fx_autofocus.comp`.
            unsafe {
                self.device.cmd_bind_pipeline(self.commands, vk::PipelineBindPoint::COMPUTE, p_autofocus.2);
                self.push.push_or_bind(&self.device, self.commands, vk::PipelineBindPoint::COMPUTE, p_autofocus.0, p_autofocus.1, &writes)?;
                self.device.cmd_push_constants(self.commands, p_autofocus.0, vk::ShaderStageFlags::COMPUTE, 0, &pc);
                self.device.cmd_dispatch(self.commands, 1, 1, 1);
            }
            self.post_fx.state_initialized = true;
        }

        // 2. Half-Res Scale-Invariant GTAO + Silhouette Rim + Colored SSGI Indirect Bounce.
        if need_ao_pass {
            let ao_raw_out = [vk::DescriptorImageInfo::default()
                .image_view(ao_raw_view)
                .image_layout(vk::ImageLayout::GENERAL)];
            let ssgi_raw_out = [vk::DescriptorImageInfo::default()
                .image_view(ssgi_raw_view)
                .image_layout(vk::ImageLayout::GENERAL)];
            let gtao_flags = (depth_is_linear as u32)
                | ((reversed_depth as u32) << 1)
                | ((ssgi_on as u32) << 2);
            let pc = push_u32_bytes(&[
                half_w,
                half_h,
                width,
                height,
                top_aspect.to_bits(),
                gtao_flags,
                0.044_f32.to_bits(),
                1.0_f32.to_bits(),
                depth_uv_scale[0].to_bits(),
                depth_uv_scale[1].to_bits(),
            ]);
            let writes = [
                vk::WriteDescriptorSet::default()
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(&depth_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::SAMPLER)
                    .image_info(&nearest_samp_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(2)
                    .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                    .image_info(&ao_raw_out),
                vk::WriteDescriptorSet::default()
                    .dst_binding(3)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(&scene_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(4)
                    .descriptor_type(vk::DescriptorType::SAMPLER)
                    .image_info(&linear_samp_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(5)
                    .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                    .image_info(&ssgi_raw_out),
            ];
            // SAFETY: descriptors & push constants match `post_fx_gtao.comp`.
            unsafe {
                self.device.cmd_bind_pipeline(self.commands, vk::PipelineBindPoint::COMPUTE, p_gtao.2);
                self.push.push_or_bind(&self.device, self.commands, vk::PipelineBindPoint::COMPUTE, p_gtao.0, p_gtao.1, &writes)?;
                self.device.cmd_push_constants(self.commands, p_gtao.0, vk::ShaderStageFlags::COMPUTE, 0, &pc);
                self.device.cmd_dispatch(self.commands, half_w.div_ceil(8), half_h.div_ceil(8), 1);
            }
        }

        // 2b. Half-Res Dual-Layer Sun Shadows (2048x2048 16-tap PCF + 16-step Metric 3D Contact Shadows).
        // Runs concurrently with Autofocus, GTAO & Bloom mip0 before the next barrier!
        if let Some(ubo) = shadow_ubo {
            let shadow_map_info = [vk::DescriptorImageInfo::default()
                .image_view(shadow_map_view)
                .image_layout(vk::ImageLayout::GENERAL)];
            let shadow_ubo_info = [vk::DescriptorBufferInfo::default()
                .buffer(ubo)
                .offset(0)
                .range(SHADOW_UBO_BYTES)];
            let shadow_raw_out = [vk::DescriptorImageInfo::default()
                .image_view(shadow_raw_view)
                .image_layout(vk::ImageLayout::GENERAL)];
            let writes = [
                vk::WriteDescriptorSet::default()
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(&depth_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(&shadow_map_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(2)
                    .descriptor_type(vk::DescriptorType::SAMPLER)
                    .image_info(&nearest_samp_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(3)
                    .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                    .buffer_info(&shadow_ubo_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(4)
                    .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                    .image_info(&shadow_raw_out),
            ];
            // SAFETY: descriptors match `post_fx_shadows.comp`.
            unsafe {
                self.device.cmd_bind_pipeline(self.commands, vk::PipelineBindPoint::COMPUTE, p_shadows.2);
                self.push.push_or_bind(&self.device, self.commands, vk::PipelineBindPoint::COMPUTE, p_shadows.0, p_shadows.1, &writes)?;
                self.device.cmd_dispatch(self.commands, half_w.div_ceil(8), half_h.div_ceil(8), 1);
            }
        }

        // 3. Bloom Pass 0 (Prefilter + 13-tap Karis Downsample: full -> mip0).
        if bloom_on {
            let (dw, dh) = bloom_down_sizes[0];
            let dst_info = [vk::DescriptorImageInfo::default()
                .image_view(bloom_down_views[0])
                .image_layout(vk::ImageLayout::GENERAL)];
            let pc = push_u32_bytes(&[
                dw,
                dh,
                width,
                height,
                0,
                0.82_f32.to_bits(),
                0.35_f32.to_bits(),
                1.0_f32.to_bits(),
            ]);
            let writes = [
                vk::WriteDescriptorSet::default()
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(&scene_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(&scene_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(2)
                    .descriptor_type(vk::DescriptorType::SAMPLER)
                    .image_info(&linear_samp_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(3)
                    .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                    .image_info(&dst_info),
            ];
            // SAFETY: descriptors & push constants match `post_fx_bloom.comp`.
            unsafe {
                self.device.cmd_bind_pipeline(self.commands, vk::PipelineBindPoint::COMPUTE, p_bloom.2);
                self.push.push_or_bind(&self.device, self.commands, vk::PipelineBindPoint::COMPUTE, p_bloom.0, p_bloom.1, &writes)?;
                self.device.cmd_push_constants(self.commands, p_bloom.0, vk::ShaderStageFlags::COMPUTE, 0, &pc);
                self.device.cmd_dispatch(self.commands, dw.div_ceil(8), dh.div_ceil(8), 1);
            }
        }

        // Barrier: wait for Autofocus (state_buf), GTAO (ao_raw), Shadows (shadow_raw), and Bloom mip0.
        self.post_fx_compute_barrier();

        // 4. Edge-Preserving Separable Bilateral Denoise for GTAO and Shadows!
        if need_ao_pass || shadow_on {
            unsafe {
                self.device.cmd_bind_pipeline(self.commands, vk::PipelineBindPoint::COMPUTE, p_bilateral.2);
            }
            let pc_h = push_u32_bytes(&[half_w, half_h, 1, 0]);
            if need_ao_pass {
                let ao_raw_in = [vk::DescriptorImageInfo::default()
                    .image_view(ao_raw_view)
                    .image_layout(vk::ImageLayout::GENERAL)];
                let ao_temp_out = [vk::DescriptorImageInfo::default()
                    .image_view(ao_temp_view)
                    .image_layout(vk::ImageLayout::GENERAL)];
                let writes_h = [
                    vk::WriteDescriptorSet::default()
                        .dst_binding(0)
                        .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                        .image_info(&ao_raw_in),
                    vk::WriteDescriptorSet::default()
                        .dst_binding(1)
                        .descriptor_type(vk::DescriptorType::SAMPLER)
                        .image_info(&nearest_samp_info),
                    vk::WriteDescriptorSet::default()
                        .dst_binding(2)
                        .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                        .image_info(&ao_temp_out),
                ];
                unsafe {
                    self.push.push_or_bind(&self.device, self.commands, vk::PipelineBindPoint::COMPUTE, p_bilateral.0, p_bilateral.1, &writes_h)?;
                    self.device.cmd_push_constants(self.commands, p_bilateral.0, vk::ShaderStageFlags::COMPUTE, 0, &pc_h);
                    self.device.cmd_dispatch(self.commands, half_w.div_ceil(8), half_h.div_ceil(8), 1);
                }
            }
            if shadow_on {
                let sh_raw_in = [vk::DescriptorImageInfo::default()
                    .image_view(shadow_raw_view)
                    .image_layout(vk::ImageLayout::GENERAL)];
                let sh_temp_out = [vk::DescriptorImageInfo::default()
                    .image_view(shadow_temp_view)
                    .image_layout(vk::ImageLayout::GENERAL)];
                let writes_h = [
                    vk::WriteDescriptorSet::default()
                        .dst_binding(0)
                        .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                        .image_info(&sh_raw_in),
                    vk::WriteDescriptorSet::default()
                        .dst_binding(1)
                        .descriptor_type(vk::DescriptorType::SAMPLER)
                        .image_info(&nearest_samp_info),
                    vk::WriteDescriptorSet::default()
                        .dst_binding(2)
                        .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                        .image_info(&sh_temp_out),
                ];
                unsafe {
                    self.push.push_or_bind(&self.device, self.commands, vk::PipelineBindPoint::COMPUTE, p_bilateral.0, p_bilateral.1, &writes_h)?;
                    self.device.cmd_push_constants(self.commands, p_bilateral.0, vk::ShaderStageFlags::COMPUTE, 0, &pc_h);
                    self.device.cmd_dispatch(self.commands, half_w.div_ceil(8), half_h.div_ceil(8), 1);
                }
            }
            self.post_fx_compute_barrier();

            let pc_v = push_u32_bytes(&[half_w, half_h, 0, 1]);
            if need_ao_pass {
                let ao_temp_in = [vk::DescriptorImageInfo::default()
                    .image_view(ao_temp_view)
                    .image_layout(vk::ImageLayout::GENERAL)];
                let ao_blur_out = [vk::DescriptorImageInfo::default()
                    .image_view(ao_blur_view)
                    .image_layout(vk::ImageLayout::GENERAL)];
                let writes_v = [
                    vk::WriteDescriptorSet::default()
                        .dst_binding(0)
                        .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                        .image_info(&ao_temp_in),
                    vk::WriteDescriptorSet::default()
                        .dst_binding(1)
                        .descriptor_type(vk::DescriptorType::SAMPLER)
                        .image_info(&nearest_samp_info),
                    vk::WriteDescriptorSet::default()
                        .dst_binding(2)
                        .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                        .image_info(&ao_blur_out),
                ];
                unsafe {
                    self.push.push_or_bind(&self.device, self.commands, vk::PipelineBindPoint::COMPUTE, p_bilateral.0, p_bilateral.1, &writes_v)?;
                    self.device.cmd_push_constants(self.commands, p_bilateral.0, vk::ShaderStageFlags::COMPUTE, 0, &pc_v);
                    self.device.cmd_dispatch(self.commands, half_w.div_ceil(8), half_h.div_ceil(8), 1);
                }
            }
            if shadow_on {
                let sh_temp_in = [vk::DescriptorImageInfo::default()
                    .image_view(shadow_temp_view)
                    .image_layout(vk::ImageLayout::GENERAL)];
                let sh_blur_out = [vk::DescriptorImageInfo::default()
                    .image_view(shadow_blur_view)
                    .image_layout(vk::ImageLayout::GENERAL)];
                let writes_v = [
                    vk::WriteDescriptorSet::default()
                        .dst_binding(0)
                        .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                        .image_info(&sh_temp_in),
                    vk::WriteDescriptorSet::default()
                        .dst_binding(1)
                        .descriptor_type(vk::DescriptorType::SAMPLER)
                        .image_info(&nearest_samp_info),
                    vk::WriteDescriptorSet::default()
                        .dst_binding(2)
                        .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                        .image_info(&sh_blur_out),
                ];
                unsafe {
                    self.push.push_or_bind(&self.device, self.commands, vk::PipelineBindPoint::COMPUTE, p_bilateral.0, p_bilateral.1, &writes_v)?;
                    self.device.cmd_push_constants(self.commands, p_bilateral.0, vk::ShaderStageFlags::COMPUTE, 0, &pc_v);
                    self.device.cmd_dispatch(self.commands, half_w.div_ceil(8), half_h.div_ceil(8), 1);
                }
            }
        }

        // 4b. Edge-Preserving Separable Bilateral Denoise for Colored SSGI Bounce Light.
        if ssgi_on {
            let ao_guide_in = [vk::DescriptorImageInfo::default()
                .image_view(ao_raw_view)
                .image_layout(vk::ImageLayout::GENERAL)];
            let ssgi_raw_in = [vk::DescriptorImageInfo::default()
                .image_view(ssgi_raw_view)
                .image_layout(vk::ImageLayout::GENERAL)];
            let ssgi_temp_out = [vk::DescriptorImageInfo::default()
                .image_view(ssgi_temp_view)
                .image_layout(vk::ImageLayout::GENERAL)];
            let pc_h = push_u32_bytes(&[half_w, half_h, 1, 0]);
            let writes_h = [
                vk::WriteDescriptorSet::default()
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(&ssgi_raw_in),
                vk::WriteDescriptorSet::default()
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(&ao_guide_in),
                vk::WriteDescriptorSet::default()
                    .dst_binding(2)
                    .descriptor_type(vk::DescriptorType::SAMPLER)
                    .image_info(&nearest_samp_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(3)
                    .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                    .image_info(&ssgi_temp_out),
            ];
            unsafe {
                self.device.cmd_bind_pipeline(self.commands, vk::PipelineBindPoint::COMPUTE, p_ssgi_blur.2);
                self.push.push_or_bind(&self.device, self.commands, vk::PipelineBindPoint::COMPUTE, p_ssgi_blur.0, p_ssgi_blur.1, &writes_h)?;
                self.device.cmd_push_constants(self.commands, p_ssgi_blur.0, vk::ShaderStageFlags::COMPUTE, 0, &pc_h);
                self.device.cmd_dispatch(self.commands, half_w.div_ceil(8), half_h.div_ceil(8), 1);
            }
            self.post_fx_compute_barrier();

            let ssgi_temp_in = [vk::DescriptorImageInfo::default()
                .image_view(ssgi_temp_view)
                .image_layout(vk::ImageLayout::GENERAL)];
            let ssgi_blur_out = [vk::DescriptorImageInfo::default()
                .image_view(ssgi_blur_view)
                .image_layout(vk::ImageLayout::GENERAL)];
            let pc_v = push_u32_bytes(&[half_w, half_h, 0, 1]);
            let writes_v = [
                vk::WriteDescriptorSet::default()
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(&ssgi_temp_in),
                vk::WriteDescriptorSet::default()
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(&ao_guide_in),
                vk::WriteDescriptorSet::default()
                    .dst_binding(2)
                    .descriptor_type(vk::DescriptorType::SAMPLER)
                    .image_info(&nearest_samp_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(3)
                    .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                    .image_info(&ssgi_blur_out),
            ];
            unsafe {
                self.push.push_or_bind(&self.device, self.commands, vk::PipelineBindPoint::COMPUTE, p_ssgi_blur.0, p_ssgi_blur.1, &writes_v)?;
                self.device.cmd_push_constants(self.commands, p_ssgi_blur.0, vk::ShaderStageFlags::COMPUTE, 0, &pc_v);
                self.device.cmd_dispatch(self.commands, half_w.div_ceil(8), half_h.div_ceil(8), 1);
            }
        }

        // 5. Remaining Bloom Pyramid (4 downsamples + 4 tent upsamples).
        if bloom_on {
            unsafe {
                self.device.cmd_bind_pipeline(self.commands, vk::PipelineBindPoint::COMPUTE, p_bloom.2);
            }
            for level in 1..5 {
                let (sw, sh) = bloom_down_sizes[level - 1];
                let (dw, dh) = bloom_down_sizes[level];
                let src = [vk::DescriptorImageInfo::default()
                    .image_view(bloom_down_views[level - 1])
                    .image_layout(vk::ImageLayout::GENERAL)];
                let dst = [vk::DescriptorImageInfo::default()
                    .image_view(bloom_down_views[level])
                    .image_layout(vk::ImageLayout::GENERAL)];
                let pc = push_u32_bytes(&[dw, dh, sw, sh, 1, 0, 0, 1.0_f32.to_bits()]);
                let writes = [
                    vk::WriteDescriptorSet::default()
                        .dst_binding(0)
                        .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                        .image_info(&src),
                    vk::WriteDescriptorSet::default()
                        .dst_binding(1)
                        .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                        .image_info(&src),
                    vk::WriteDescriptorSet::default()
                        .dst_binding(2)
                        .descriptor_type(vk::DescriptorType::SAMPLER)
                        .image_info(&linear_samp_info),
                    vk::WriteDescriptorSet::default()
                        .dst_binding(3)
                        .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                        .image_info(&dst),
                ];
                unsafe {
                    self.push.push_or_bind(&self.device, self.commands, vk::PipelineBindPoint::COMPUTE, p_bloom.0, p_bloom.1, &writes)?;
                    self.device.cmd_push_constants(self.commands, p_bloom.0, vk::ShaderStageFlags::COMPUTE, 0, &pc);
                    self.device.cmd_dispatch(self.commands, dw.div_ceil(8), dh.div_ceil(8), 1);
                }
                self.post_fx_compute_barrier();
            }
            for level in (0..4).rev() {
                let coarser_view = if level == 3 { bloom_down_views[4] } else { bloom_up_views[level + 1] };
                let (sw, sh) = bloom_down_sizes[level + 1];
                let (dw, dh) = bloom_down_sizes[level];
                let src = [vk::DescriptorImageInfo::default()
                    .image_view(coarser_view)
                    .image_layout(vk::ImageLayout::GENERAL)];
                let merge = [vk::DescriptorImageInfo::default()
                    .image_view(bloom_down_views[level])
                    .image_layout(vk::ImageLayout::GENERAL)];
                let dst = [vk::DescriptorImageInfo::default()
                    .image_view(bloom_up_views[level])
                    .image_layout(vk::ImageLayout::GENERAL)];
                let pc = push_u32_bytes(&[dw, dh, sw, sh, 2, 0, 0, 1.25_f32.to_bits()]);
                let writes = [
                    vk::WriteDescriptorSet::default()
                        .dst_binding(0)
                        .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                        .image_info(&src),
                    vk::WriteDescriptorSet::default()
                        .dst_binding(1)
                        .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                        .image_info(&merge),
                    vk::WriteDescriptorSet::default()
                        .dst_binding(2)
                        .descriptor_type(vk::DescriptorType::SAMPLER)
                        .image_info(&linear_samp_info),
                    vk::WriteDescriptorSet::default()
                        .dst_binding(3)
                        .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                        .image_info(&dst),
                ];
                unsafe {
                    self.push.push_or_bind(&self.device, self.commands, vk::PipelineBindPoint::COMPUTE, p_bloom.0, p_bloom.1, &writes)?;
                    self.device.cmd_push_constants(self.commands, p_bloom.0, vk::ShaderStageFlags::COMPUTE, 0, &pc);
                    self.device.cmd_dispatch(self.commands, dw.div_ceil(8), dh.div_ceil(8), 1);
                }
                self.post_fx_compute_barrier();
            }
        }

        // 6. Half-Res 24-Tap Circular Bokeh Dynamic Depth of Field.
        if dof_on {
            let dof_out = [vk::DescriptorImageInfo::default()
                .image_view(dof_half_view)
                .image_layout(vk::ImageLayout::GENERAL)];
            let dof_flags = (depth_is_linear as u32) | ((reversed_depth as u32) << 1);
            let pc = push_u32_bytes(&[
                half_w,
                half_h,
                scene_mode as u32,
                cfg.dof_mode.shader_id(),
                dof_flags,
                cfg.dof_strength.to_bits(),
                top_aspect.to_bits(),
                0,
                depth_uv_scale[0].to_bits(),
                depth_uv_scale[1].to_bits(),
            ]);
            let writes = [
                vk::WriteDescriptorSet::default()
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(&scene_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(&depth_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(2)
                    .descriptor_type(vk::DescriptorType::SAMPLER)
                    .image_info(&linear_samp_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(3)
                    .descriptor_type(vk::DescriptorType::SAMPLER)
                    .image_info(&nearest_samp_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(4)
                    .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                    .buffer_info(&state_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(5)
                    .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                    .image_info(&dof_out),
            ];
            // SAFETY: descriptors & push constants match `post_fx_dof.comp`.
            unsafe {
                self.device.cmd_bind_pipeline(self.commands, vk::PipelineBindPoint::COMPUTE, p_dof.2);
                self.push.push_or_bind(&self.device, self.commands, vk::PipelineBindPoint::COMPUTE, p_dof.0, p_dof.1, &writes)?;
                self.device.cmd_push_constants(self.commands, p_dof.0, vk::ShaderStageFlags::COMPUTE, 0, &pc);
                self.device.cmd_dispatch(self.commands, half_w.div_ceil(8), half_h.div_ceil(8), 1);
            }
        }

        // Final barrier before full-resolution Composite pass.
        self.post_fx_compute_barrier();

        // 7. Full-Resolution Linear-Light Composite (writes back into C.image!).
        {
            let ao_view_bound = if need_ao_pass { ao_blur_view } else { self.blank.view };
            let bloom_view_bound = if bloom_on { bloom_up_views[0] } else { self.blank.view };
            let dof_view_bound = if dof_on { dof_half_view } else { self.blank.view };
            let shadow_view_bound = if shadow_on { shadow_blur_view } else { self.blank.view };
            let ssgi_view_bound = if ssgi_on { ssgi_blur_view } else { self.blank.view };

            let ao_info = [vk::DescriptorImageInfo::default()
                .image_view(ao_view_bound)
                .image_layout(vk::ImageLayout::GENERAL)];
            let bloom_info = [vk::DescriptorImageInfo::default()
                .image_view(bloom_view_bound)
                .image_layout(vk::ImageLayout::GENERAL)];
            let dof_info = [vk::DescriptorImageInfo::default()
                .image_view(dof_view_bound)
                .image_layout(vk::ImageLayout::GENERAL)];
            let shadow_info = [vk::DescriptorImageInfo::default()
                .image_view(shadow_view_bound)
                .image_layout(vk::ImageLayout::GENERAL)];
            let ssgi_info = [vk::DescriptorImageInfo::default()
                .image_view(ssgi_view_bound)
                .image_layout(vk::ImageLayout::GENERAL)];
            let out_info = [vk::DescriptorImageInfo::default()
                .image_view(color_view)
                .image_layout(vk::ImageLayout::GENERAL)];

            let comp_flags = (depth_is_linear as u32)
                | ((reversed_depth as u32) << 1)
                | ((gtao_on as u32) << 2)
                | ((bloom_on as u32) << 3)
                | ((atmo_on as u32) << 4)
                | ((dof_on as u32) << 5)
                | ((shadow_on as u32) << 6)
                | ((is_indoor_baked as u32) << 7)
                | ((ssgi_on as u32) << 8);
            let pc = push_u32_bytes(&[
                width,
                height,
                comp_flags,
                cfg.tonemap.shader_id(),
                scene_mode as u32,
                cfg.gtao_strength.to_bits(),
                cfg.bloom_strength.to_bits(),
                cfg.atmosphere_strength.to_bits(),
                cfg.dof_strength.to_bits(),
                cfg.vibrance.to_bits(),
                depth_uv_scale[0].to_bits(),
                depth_uv_scale[1].to_bits(),
                cfg.shadow_strength.to_bits(),
                cfg.ssgi_strength.to_bits(),
            ]);
            let writes = [
                vk::WriteDescriptorSet::default()
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(&scene_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(&depth_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(2)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(&ao_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(3)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(&bloom_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(4)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(&dof_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(5)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(&shadow_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(6)
                    .descriptor_type(vk::DescriptorType::SAMPLER)
                    .image_info(&linear_samp_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(7)
                    .descriptor_type(vk::DescriptorType::SAMPLER)
                    .image_info(&nearest_samp_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(8)
                    .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                    .buffer_info(&state_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(9)
                    .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                    .image_info(&out_info),
                vk::WriteDescriptorSet::default()
                    .dst_binding(10)
                    .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                    .image_info(&ssgi_info),
            ];
            // SAFETY: descriptors & push constants match `post_fx_composite.comp`.
            unsafe {
                self.device.cmd_bind_pipeline(self.commands, vk::PipelineBindPoint::COMPUTE, p_composite.2);
                self.push.push_or_bind(&self.device, self.commands, vk::PipelineBindPoint::COMPUTE, p_composite.0, p_composite.1, &writes)?;
                self.device.cmd_push_constants(self.commands, p_composite.0, vk::ShaderStageFlags::COMPUTE, 0, &pc);
                self.device.cmd_dispatch(self.commands, width.div_ceil(8), height.div_ceil(8), 1);
            }
        }

        if twin {
            self.surfaces[color_idx].twin_changed();
        } else {
            self.surfaces[color_idx].replaced();
        }
        self.reset_command_state();
        self.unfenced = true;
        self.barrier();
        Ok(shadow_snapshot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proj_detection_handles_standard_and_3ds_rotated_and_rejects_2d_ortho() {
        // 3DS 90°-rotated perspective projection (near=1.0, far=1000.0, PICA z in [-w, 0]).
        let n = 1.0f32;
        let f = 1000.0f32;
        let rot_proj = [
            [0.0, 1.8, 0.0, 0.0],
            [-1.08, 0.0, 0.0, 0.0],
            [0.0, 0.0, f / (f - n), (n * f) / (f - n)],
            [0.0, 0.0, -1.0, 0.0],
        ];
        assert!(is_perspective_proj(&rot_proj));

        let mut words = vec![0u32; SHADING_WORDS];
        for r in 0..4 {
            for c in 0..4 {
                words[86 * 4 + r * 4 + c] = rot_proj[r][c].to_bits();
            }
        }
        let (slot, wzyx, detected) = detect_proj_matrix(&words).expect("detect 3DS rotated proj");
        assert_eq!(slot, 86);
        assert!(!wzyx);
        assert!(proj_matrices_match(&rot_proj, &detected));

        // Also verify PICA `.wzyx`-swizzled projection matrix in slot 0.
        let mut wzyx_words = vec![0u32; SHADING_WORDS];
        for r in 0..4 {
            wzyx_words[r * 4] = rot_proj[r][3].to_bits();
            wzyx_words[r * 4 + 1] = rot_proj[r][2].to_bits();
            wzyx_words[r * 4 + 2] = rot_proj[r][1].to_bits();
            wzyx_words[r * 4 + 3] = rot_proj[r][0].to_bits();
        }
        let (slot2, wzyx2, det2) = detect_proj_matrix(&wzyx_words).expect("detect wzyx proj");
        assert_eq!(slot2, 0);
        assert!(wzyx2);
        assert!(proj_matrices_match(&rot_proj, &det2));

        // Verify exact unprojection round-trip (d_raw = -position.z / position.w).
        let inv = invert_mat4_f64(&rot_proj).expect("invert");
        let p_view = [3.5f32, -2.0, -25.0, 1.0];
        let clip = mul_mat4_vec4(&rot_proj, p_view);
        let uv_x = (clip[0] / clip[3]) * 0.5 + 0.5;
        let uv_y = (clip[1] / clip[3]) * 0.5 + 0.5;
        let d_raw = -clip[2] / clip[3];
        assert!(d_raw > 0.0 && d_raw < 1.0, "d_raw={d_raw}");
        let back = mul_mat4_vec4(&inv, [uv_x * 2.0 - 1.0, uv_y * 2.0 - 1.0, -d_raw, 1.0]);
        for i in 0..3 {
            let rec = back[i] / back[3];
            assert!((rec - p_view[i]).abs() < 1e-3, "axis {i}: {rec} vs {}", p_view[i]);
        }

        // Verify shadow matrix orders points closer to the sun to SMALLER Vulkan depth `gl_Position.z`!
        let mats = build_shadow_matrices(&rot_proj, [0.0, 1.0, 0.0], crate::PostFxSceneMode::LandBattle, false)
            .expect("shadow mats");
        assert!((mats.z_near - 1.0).abs() < 1e-2, "z_near={}", mats.z_near);
        let pit_head = [0.0f32, 10.0, -30.0, 1.0];
        let ground = [0.0f32, 0.0, -30.0, 1.0];
        let sh_head = mul_mat4_vec4(&mats.shadow_shader, pit_head);
        let sh_ground = mul_mat4_vec4(&mats.shadow_shader, ground);
        let vk_z_head = -sh_head[2];
        let vk_z_ground = -sh_ground[2];
        let sample_z_head = mul_mat4_vec4(&mats.shadow_sample, pit_head)[2];
        let sample_z_ground = mul_mat4_vec4(&mats.shadow_sample, ground)[2];
        assert!((vk_z_head - sample_z_head).abs() < 1e-5);
        assert!((vk_z_ground - sample_z_ground).abs() < 1e-5);
        assert!(vk_z_head < vk_z_ground, "head {vk_z_head} must be closer to sun than ground {vk_z_ground}");

        // Orthographic 2D HUD matrix must be rejected.
        let ortho_2d = [
            [2.0 / 240.0, 0.0, 0.0, -1.0],
            [0.0, 2.0 / 400.0, 0.0, -1.0],
            [0.0, 0.0, -1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        assert!(!is_perspective_proj(&ortho_2d));

        // Verify indoor baked-light room detection vs outdoor sunlit scene.
        let mut indoor = ShadowFrame::default();
        indoor.unlit_opaque_verts = 5600;
        indoor.first_lit_dir = Some([0.14, 0.55, 0.82]);
        indoor.dominant_lit_dir = Some([0.62, 0.19, 0.76]);
        indoor.dominant_lit_diff = 0.30;
        indoor.sun_min_dot = 0.815;
        let (in_dir, in_flag) = indoor.resolve_shadow_light(crate::PostFxSceneMode::LandBattle);
        assert!(in_flag, "baked castle hall must trigger indoor overhead shadow mode");
        assert!(in_dir[1] > 0.90, "indoor overhead light must point nearly straight up: {in_dir:?}");
        assert!(!indoor.is_indoor_baked(crate::PostFxSceneMode::AirBattle));

        let mut outdoor = ShadowFrame::default();
        outdoor.unlit_opaque_verts = 2000;
        outdoor.first_lit_dir = Some([0.35, 0.78, 0.52]);
        outdoor.dominant_lit_dir = Some([0.35, 0.78, 0.52]);
        outdoor.dominant_lit_diff = 0.85;
        outdoor.sun_min_dot = 0.99;
        let (out_dir, out_flag) = outdoor.resolve_shadow_light(crate::PostFxSceneMode::LandBattle);
        assert!(!out_flag, "consistent bright outdoor sun must keep directional shadow mode");
        assert!((out_dir[0] - 0.35).abs() < 1e-4);
    }
}

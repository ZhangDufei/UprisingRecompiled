//! Real-time 3D-only Post-Processing configuration (Lighting, GTAO, Soft Bloom,
//! Filmic Tone Mapping, Atmospheric Haze/Rim Light, and Scene-Aware Dynamic DoF).
//!
//! All passes run exclusively on the 3D top-screen color+depth render targets
//! BEFORE native 2D HUD, subtitles, and mirrored battle HUD/portraits are drawn,
//! keeping crosshairs, portraits, text, and menus 100% crisp.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::RwLock;

/// Filmic tone mapping & color-grading curve applied in linear space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToneMapMode {
    /// Original 3DS colors untouched (linear passthrough; GTAO/Bloom/DoF still work).
    Off,
    /// Crisp Nintendo-style AgX curve preserving bright skies, golden highlights,
    /// and lush saturation without neon hue clipping.
    #[default]
    AgxCrisp,
    /// Richer high-contrast ACES Filmic curve for a dramatic cinematic presentation.
    AcesFilmic,
}

impl ToneMapMode {
    pub const ALL: [ToneMapMode; 3] = [
        ToneMapMode::Off,
        ToneMapMode::AgxCrisp,
        ToneMapMode::AcesFilmic,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ToneMapMode::Off => "Off (Original Colors)",
            ToneMapMode::AgxCrisp => "AgX Crisp (Nintendo)",
            ToneMapMode::AcesFilmic => "ACES Filmic (Cinematic)",
        }
    }

    pub fn shader_id(self) -> u32 {
        match self {
            ToneMapMode::Off => 0,
            ToneMapMode::AgxCrisp => 1,
            ToneMapMode::AcesFilmic => 2,
        }
    }
}

/// Dynamic Depth of Field behavior mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DofMode {
    /// Depth of Field disabled.
    Off,
    /// Scene-aware 3-mode Adaptive DoF:
    /// - Air Battles: subtle far-horizon atmospheric blur only (Pit + enemies 100% sharp).
    /// - Land Battles: near-protected combat DoF with smooth temporally-damped focal pull.
    /// - Cutscenes / Solo Hub / Idol & Weapon Showcase: richer cinematic bokeh.
    #[default]
    Adaptive,
    /// Stronger cinema-grade shallow bokeh across all 3D scenes (while still keeping Pit sharp).
    Cinematic,
}

impl DofMode {
    pub const ALL: [DofMode; 3] = [DofMode::Off, DofMode::Adaptive, DofMode::Cinematic];

    pub fn name(self) -> &'static str {
        match self {
            DofMode::Off => "Off",
            DofMode::Adaptive => "Adaptive (Air / Land / Cutscene)",
            DofMode::Cinematic => "Cinematic (Rich Bokeh)",
        }
    }

    pub fn shader_id(self) -> u32 {
        match self {
            DofMode::Off => 0,
            DofMode::Adaptive => 1,
            DofMode::Cinematic => 2,
        }
    }
}

/// Real-time 3D directional sun shadow mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShadowMode {
    /// Dynamic shadows disabled (original 3DS lighting & blob shadows only).
    Off,
    /// Screen-Space Ray-Marched Sun Contact Shadows along the live chapter sun vector (ultra-fast).
    ContactOnly,
    /// True 2048x2048 3D PCF Soft Shadow Map + Screen-Space Contact Shadows (AAA dual-layer).
    #[default]
    Full3d,
}

impl ShadowMode {
    pub const ALL: [ShadowMode; 3] = [
        ShadowMode::Off,
        ShadowMode::ContactOnly,
        ShadowMode::Full3d,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ShadowMode::Off => "Off",
            ShadowMode::ContactOnly => "Contact Shadows (Fast)",
            ShadowMode::Full3d => "3D Shadow Map + Contact (AAA)",
        }
    }

    pub fn shader_id(self) -> u32 {
        match self {
            ShadowMode::Off => 0,
            ShadowMode::ContactOnly => 1,
            ShadowMode::Full3d => 2,
        }
    }
}

/// Vulkan hardware smooth Phong Tessellation mode for 3D curved silhouettes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeshTessMode {
    /// Hardware tessellation disabled (original 3DS low-poly triangle silhouettes).
    Off,
    /// Curvature & screen-size adaptive Phong Tessellation (up to 4x per edge, crease-safe).
    #[default]
    Balanced,
    /// Maximum smoothness (up to 6x per edge, richer tangent-plane curvature for close-ups).
    Ultra,
}

impl MeshTessMode {
    pub const ALL: [MeshTessMode; 3] = [
        MeshTessMode::Off,
        MeshTessMode::Balanced,
        MeshTessMode::Ultra,
    ];

    pub fn name(self) -> &'static str {
        match self {
            MeshTessMode::Off => "Off (Original 3DS Polygons)",
            MeshTessMode::Balanced => "Balanced (Adaptive 5x Phong)",
            MeshTessMode::Ultra => "Ultra (Smooth 8x Phong)",
        }
    }

    /// Returns `(max_level, phong_alpha)` uniforms for `tess.tesc` and `tess.tese`.
    /// Tuned so 5-6 sided 3DS character limbs and curved weapons round smoothly without ballooning.
    pub const fn shader_params(self) -> (f32, f32) {
        match self {
            MeshTessMode::Off => (0.0, 0.0),
            MeshTessMode::Balanced => (5.0, 0.56),
            MeshTessMode::Ultra => (8.0, 0.68),
        }
    }
}

/// Curated one-click visual presets exposed in `Esc -> Settings -> Graphics`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PostFxPreset {
    /// Completely bypasses all post-processing passes (zero GPU overhead).
    Off,
    /// Bright, airy, crisp Nintendo remaster look (recommended default).
    #[default]
    NintendoCrisp,
    /// Deeper contact shadows, warmer filmic ACES contrast, richer bloom & cinematic bokeh.
    Cinematic,
    /// User-customized mix of individual toggles and strength sliders.
    Custom,
}

impl PostFxPreset {
    pub const ALL: [PostFxPreset; 4] = [
        PostFxPreset::Off,
        PostFxPreset::NintendoCrisp,
        PostFxPreset::Cinematic,
        PostFxPreset::Custom,
    ];

    pub fn name(self) -> &'static str {
        match self {
            PostFxPreset::Off => "Off (Original 3DS)",
            PostFxPreset::NintendoCrisp => "Nintendo Crisp (Recommended)",
            PostFxPreset::Cinematic => "Cinematic Remaster",
            PostFxPreset::Custom => "Custom",
        }
    }
}

/// Live gameplay phase fed from the frontend so Adaptive DoF & Atmospheric Haze
/// tailor themselves to Air Battle vs. Land Battle vs. Cutscene/Hub Showcase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum PostFxSceneMode {
    /// Non-battle 3D scenes: Cutscenes, Solo Hub, Weapon Preview, Idol Viewer, Title sky.
    #[default]
    Showcase = 0,
    /// On-foot / Vehicle Land Battle: near-protected combat DoF + smooth focus pull.
    LandBattle = 1,
    /// Rail-shooter Air Battle: far-horizon atmospheric DoF only (max visibility & clarity).
    AirBattle = 2,
    /// Pure 2D UI / Menu / Pause screen: skip 3D post-processing completely.
    Menu2d = 3,
}

impl PostFxSceneMode {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::LandBattle,
            2 => Self::AirBattle,
            3 => Self::Menu2d,
            _ => Self::Showcase,
        }
    }
}

/// Complete live Post-FX parameter set shared between the UI (`zakuro`) and
/// the Vulkan 3D rasterizer (`zakuro-gpu`).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PostFxConfig {
    pub preset: PostFxPreset,
    /// Master switch for Horizon-Based Ground-Truth Ambient Occlusion (GTAO).
    pub gtao_enabled: bool,
    /// GTAO contact shadow strength (`0.0..=1.5`).
    pub gtao_strength: f32,
    /// Master switch for 5-level soft HDR Dual-Kawase / Karis Bloom.
    pub bloom_enabled: bool,
    /// Soft Bloom intensity (`0.0..=1.5`).
    pub bloom_strength: f32,
    /// Linear-space filmic tone mapping curve (`Off`, `AgxCrisp`, `AcesFilmic`).
    pub tonemap: ToneMapMode,
    /// Color vibrance / lushness adjustment (`-0.30..=0.50`, `0.0` neutral).
    pub vibrance: f32,
    /// Master switch for depth-driven live-sky Atmospheric Haze & subtle silhouette Rim Light.
    pub atmosphere_enabled: bool,
    /// Atmospheric Haze & Rim Light intensity (`0.0..=1.5`).
    pub atmosphere_strength: f32,
    /// Scene-aware Dynamic Depth of Field mode (`Off`, `Adaptive`, `Cinematic`).
    pub dof_mode: DofMode,
    /// Dynamic Depth of Field bokeh strength (`0.0..=1.5`).
    pub dof_strength: f32,
    /// Real-time 3D dynamic shadow mode (`Off`, `ContactOnly`, `Full3d`).
    pub shadow_mode: ShadowMode,
    /// Dynamic shadow darkness/presence (`0.0..=1.5`).
    pub shadow_strength: f32,
    /// Soft shadow penumbra radius multiplier (`0.25..=2.0`).
    pub shadow_softness: f32,
    /// Master switch for real-time PBR materials (GGX specular/metallic, IBL, micro-normal
    /// relief, and companion Ubisoft CHORD `_nrm`/`_orm`/`_emi` maps).
    pub pbr_enabled: bool,
    /// Global PBR material shading & metallic/IBL intensity (`0.0..=1.5`).
    pub pbr_strength: f32,
    /// Surface normal/micro-bump relief strength (`0.0..=1.5`).
    pub pbr_bump_strength: f32,
    /// Parallax Occlusion Mapping (POM) 3D surface depth strength (`0.0..=1.5`).
    pub pbr_pom_strength: f32,
    /// Master switch for half-res Screen-Space Global Illumination (colored indirect bounce).
    pub ssgi_enabled: bool,
    /// SSGI colored indirect light bounce intensity (`0.0..=1.5`).
    pub ssgi_strength: f32,
    /// Vulkan hardware Phong Tessellation mode for smooth curved 3D silhouettes.
    pub tess_mode: MeshTessMode,
}

impl Default for PostFxConfig {
    fn default() -> Self {
        Self::nintendo_crisp()
    }
}

impl PostFxConfig {
    pub const fn off() -> Self {
        Self {
            preset: PostFxPreset::Off,
            gtao_enabled: false,
            gtao_strength: 0.0,
            bloom_enabled: false,
            bloom_strength: 0.0,
            tonemap: ToneMapMode::Off,
            vibrance: 0.0,
            atmosphere_enabled: false,
            atmosphere_strength: 0.0,
            dof_mode: DofMode::Off,
            dof_strength: 0.0,
            shadow_mode: ShadowMode::Off,
            shadow_strength: 0.0,
            shadow_softness: 1.0,
            pbr_enabled: false,
            pbr_strength: 0.0,
            pbr_bump_strength: 0.0,
            pbr_pom_strength: 0.0,
            ssgi_enabled: false,
            ssgi_strength: 0.0,
            tess_mode: MeshTessMode::Off,
        }
    }

    pub const fn nintendo_crisp() -> Self {
        Self {
            preset: PostFxPreset::NintendoCrisp,
            gtao_enabled: true,
            gtao_strength: 0.72,
            bloom_enabled: true,
            bloom_strength: 0.48,
            tonemap: ToneMapMode::AgxCrisp,
            vibrance: 0.14,
            atmosphere_enabled: true,
            atmosphere_strength: 0.42,
            dof_mode: DofMode::Adaptive,
            dof_strength: 0.55,
            shadow_mode: ShadowMode::Full3d,
            shadow_strength: 0.78,
            shadow_softness: 1.0,
            pbr_enabled: true,
            pbr_strength: 1.00,
            pbr_bump_strength: 1.05,
            pbr_pom_strength: 0.85,
            ssgi_enabled: true,
            ssgi_strength: 0.75,
            tess_mode: MeshTessMode::Balanced,
        }
    }

    pub const fn cinematic() -> Self {
        Self {
            preset: PostFxPreset::Cinematic,
            gtao_enabled: true,
            gtao_strength: 1.05,
            bloom_enabled: true,
            bloom_strength: 0.72,
            tonemap: ToneMapMode::AcesFilmic,
            vibrance: 0.20,
            atmosphere_enabled: true,
            atmosphere_strength: 0.68,
            dof_mode: DofMode::Cinematic,
            dof_strength: 0.85,
            shadow_mode: ShadowMode::Full3d,
            shadow_strength: 1.05,
            shadow_softness: 1.15,
            pbr_enabled: true,
            pbr_strength: 1.20,
            pbr_bump_strength: 1.25,
            pbr_pom_strength: 1.10,
            ssgi_enabled: true,
            ssgi_strength: 1.00,
            tess_mode: MeshTessMode::Ultra,
        }
    }

    pub fn from_preset(preset: PostFxPreset) -> Self {
        match preset {
            PostFxPreset::Off => Self::off(),
            PostFxPreset::NintendoCrisp => Self::nintendo_crisp(),
            PostFxPreset::Cinematic => Self::cinematic(),
            PostFxPreset::Custom => Self {
                preset: PostFxPreset::Custom,
                ..Self::nintendo_crisp()
            },
        }
    }

    /// Clamps every float slider to safe finite bounds so corrupt TOML never causes NaN.
    pub fn sanitize(&mut self) {
        let clamp = |v: f32, lo: f32, hi: f32, fallback: f32| -> f32 {
            if v.is_finite() { v.clamp(lo, hi) } else { fallback }
        };
        let def = Self::nintendo_crisp();
        self.gtao_strength = clamp(self.gtao_strength, 0.0, 1.5, def.gtao_strength);
        self.bloom_strength = clamp(self.bloom_strength, 0.0, 1.5, def.bloom_strength);
        self.vibrance = clamp(self.vibrance, -0.30, 0.50, def.vibrance);
        self.atmosphere_strength = clamp(self.atmosphere_strength, 0.0, 1.5, def.atmosphere_strength);
        self.dof_strength = clamp(self.dof_strength, 0.0, 1.5, def.dof_strength);
        self.shadow_strength = clamp(self.shadow_strength, 0.0, 1.5, def.shadow_strength);
        self.shadow_softness = clamp(self.shadow_softness, 0.25, 2.0, def.shadow_softness);
        self.pbr_strength = clamp(self.pbr_strength, 0.0, 1.5, def.pbr_strength);
        self.pbr_bump_strength = clamp(self.pbr_bump_strength, 0.0, 1.5, def.pbr_bump_strength);
        self.pbr_pom_strength = clamp(self.pbr_pom_strength, 0.0, 1.5, def.pbr_pom_strength);
        self.ssgi_strength = clamp(self.ssgi_strength, 0.0, 1.5, def.ssgi_strength);
    }

    /// Returns `true` when at least one visual enhancement pass (Post-FX, PBR, or Tessellation) is active.
    pub fn any_active(self) -> bool {
        self.any_post_fx_pass() || self.pbr_active() || self.tess_active()
    }

    pub fn tess_active(self) -> bool {
        self.tess_mode != MeshTessMode::Off
    }

    /// Returns `true` when at least one compute Post-FX pass is active.
    pub fn any_post_fx_pass(self) -> bool {
        (self.gtao_enabled && self.gtao_strength > 0.005)
            || (self.bloom_enabled && self.bloom_strength > 0.005)
            || self.tonemap != ToneMapMode::Off
            || self.vibrance.abs() > 0.005
            || (self.atmosphere_enabled && self.atmosphere_strength > 0.005)
            || (self.dof_mode != DofMode::Off && self.dof_strength > 0.005)
            || self.shadows_active()
            || self.ssgi_active()
    }

    pub fn pbr_active(self) -> bool {
        self.pbr_enabled && self.pbr_strength > 0.005
    }

    pub fn ssgi_active(self) -> bool {
        self.ssgi_enabled && self.ssgi_strength > 0.005
    }

    pub fn gtao_active(self) -> bool {
        self.gtao_enabled && self.gtao_strength > 0.005
    }

    pub fn bloom_active(self) -> bool {
        self.bloom_enabled && self.bloom_strength > 0.005
    }

    pub fn dof_active(self) -> bool {
        self.dof_mode != DofMode::Off && self.dof_strength > 0.005
    }

    pub fn shadows_active(self) -> bool {
        self.shadow_mode != ShadowMode::Off && self.shadow_strength > 0.005
    }

    pub fn shadow_map_active(self) -> bool {
        self.shadow_mode == ShadowMode::Full3d && self.shadow_strength > 0.005
    }

    /// Detects whether current individual controls still match a built-in preset,
    /// otherwise switches `preset` to `PostFxPreset::Custom`.
    pub fn sync_preset_label(&mut self) {
        let eq = |a: f32, b: f32| (a - b).abs() < 0.005;
        let matches_cfg = |other: Self| {
            self.gtao_enabled == other.gtao_enabled
                && (!self.gtao_enabled || eq(self.gtao_strength, other.gtao_strength))
                && self.bloom_enabled == other.bloom_enabled
                && (!self.bloom_enabled || eq(self.bloom_strength, other.bloom_strength))
                && self.tonemap == other.tonemap
                && eq(self.vibrance, other.vibrance)
                && self.atmosphere_enabled == other.atmosphere_enabled
                && (!self.atmosphere_enabled || eq(self.atmosphere_strength, other.atmosphere_strength))
                && self.dof_mode == other.dof_mode
                && (self.dof_mode == DofMode::Off || eq(self.dof_strength, other.dof_strength))
                && self.shadow_mode == other.shadow_mode
                && (self.shadow_mode == ShadowMode::Off
                    || (eq(self.shadow_strength, other.shadow_strength)
                        && eq(self.shadow_softness, other.shadow_softness)))
                && self.pbr_enabled == other.pbr_enabled
                && (!self.pbr_enabled
                    || (eq(self.pbr_strength, other.pbr_strength)
                        && eq(self.pbr_bump_strength, other.pbr_bump_strength)
                        && eq(self.pbr_pom_strength, other.pbr_pom_strength)))
                && self.ssgi_enabled == other.ssgi_enabled
                && (!self.ssgi_enabled || eq(self.ssgi_strength, other.ssgi_strength))
                && self.tess_mode == other.tess_mode
        };
        if !self.any_active() {
            self.preset = PostFxPreset::Off;
        } else if matches_cfg(Self::nintendo_crisp()) {
            self.preset = PostFxPreset::NintendoCrisp;
        } else if matches_cfg(Self::cinematic()) {
            self.preset = PostFxPreset::Cinematic;
        } else {
            self.preset = PostFxPreset::Custom;
        }
    }
}

static POST_FX_CONFIG: RwLock<PostFxConfig> = RwLock::new(PostFxConfig::nintendo_crisp());
static POST_FX_SCENE_MODE: AtomicU8 = AtomicU8::new(PostFxSceneMode::Showcase as u8);
static POST_FX_Z_TARGET: AtomicBool = AtomicBool::new(false);

/// Updates the active live Post-FX configuration read by `zakuro-gpu`.
pub fn set_post_fx_config(mut cfg: PostFxConfig) {
    cfg.sanitize();
    if let Ok(mut guard) = POST_FX_CONFIG.write() {
        *guard = cfg;
    }
}

/// Returns the active live Post-FX configuration.
pub fn post_fx_config() -> PostFxConfig {
    POST_FX_CONFIG
        .read()
        .map(|g| *g)
        .unwrap_or_else(|_| PostFxConfig::nintendo_crisp())
}

/// Updates the active live gameplay phase for Scene-Aware DoF & Atmosphere.
pub fn set_post_fx_scene_mode(mode: PostFxSceneMode) {
    POST_FX_SCENE_MODE.store(mode as u8, Ordering::Relaxed);
}

/// Returns the active live gameplay phase.
pub fn post_fx_scene_mode() -> PostFxSceneMode {
    PostFxSceneMode::from_u8(POST_FX_SCENE_MODE.load(Ordering::Relaxed))
}

/// Sets whether Z-Targeting / Lock-On is currently active (accelerates Land Battle focus pull).
pub fn set_post_fx_z_target(active: bool) {
    POST_FX_Z_TARGET.store(active, Ordering::Relaxed);
}

/// Returns whether Z-Targeting / Lock-On is currently active.
pub fn post_fx_z_target() -> bool {
    POST_FX_Z_TARGET.load(Ordering::Relaxed)
}

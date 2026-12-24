//! what the user chose, kept between runs in the system's place for
//! settings.

use std::path::{Path, PathBuf};

use gilrs::Button;
use serde::de::IntoDeserializer;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use winit::event::MouseButton;
use winit::keyboard::{KeyCode, ModifiersState};
use zakuro_core::services::hid::PadState;
use zakuro_gpu::ScreenLayout;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Renderer {
    #[default]
    Vulkan,
    OpenGl,
}

impl Renderer {
    pub fn name(self) -> &'static str {
        match self {
            Renderer::Vulkan => "Vulkan",
            Renderer::OpenGl => "OpenGL",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Renderer::Vulkan => "Vulkan",
            Renderer::OpenGl => "OpenGL (Software)",
        }
    }
}

/// What a launch does about an unconfirmed graphics backend change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RendererTrial {
    /// no change waiting.
    None,
    /// this launch tries `renderer`; it is kept once the player confirms it.
    Trying { back_to: Renderer },
    /// the last launch tried `failed` and was never confirmed, so this one went back.
    WentBack { failed: Renderer },
}

/// Controls when the built-in top-right KIU parchment achievement toast appears.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AchievementPopupMode {
    /// Show in-app parchment popups standalone; suppress automatically when RecompLauncher (`RL_SESSION`) is connected.
    #[default]
    Auto,
    /// Always show in-app parchment popups (even alongside RecompLauncher).
    Always,
    /// Never show in-app parchment popups (achievements still unlock and save silently).
    Off,
}

impl AchievementPopupMode {
    pub const ALL: [AchievementPopupMode; 3] = [
        AchievementPopupMode::Auto,
        AchievementPopupMode::Always,
        AchievementPopupMode::Off,
    ];

    pub fn name(self) -> &'static str {
        match self {
            AchievementPopupMode::Auto => "Auto",
            AchievementPopupMode::Always => "Always",
            AchievementPopupMode::Off => "Off",
        }
    }

    pub fn should_show_toast(self, rl_connected: bool) -> bool {
        match self {
            AchievementPopupMode::Auto => !rl_connected,
            AchievementPopupMode::Always => true,
            AchievementPopupMode::Off => false,
        }
    }
}

/// Voice acting language used when a Japanese Voice Pack (Undub) has been imported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceLanguage {
    /// Original voices from the installed USA/European ROM.
    #[default]
    English,
    /// Japanese voices overlaid from an imported Undub / Japanese ROM voice pack.
    Japanese,
}

impl VoiceLanguage {
    pub const ALL: [VoiceLanguage; 2] = [VoiceLanguage::English, VoiceLanguage::Japanese];

    pub fn name(self) -> &'static str {
        match self {
            VoiceLanguage::English => "English (Default)",
            VoiceLanguage::Japanese => "Japanese (Undub)",
        }
    }
}

/// How the desktop window is presented on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowMode {
    /// Standard resizable window with title bar and borders.
    #[default]
    Windowed,
    /// Borderless window filling the monitor with instant Alt+Tab / Cmd+Tab and no display mode switch.
    Borderless,
    /// True fullscreen (exclusive video mode on Windows/X11, native Fullscreen Space on macOS).
    Fullscreen,
}

impl WindowMode {
    pub const ALL: [WindowMode; 3] = [WindowMode::Windowed, WindowMode::Borderless, WindowMode::Fullscreen];

    pub fn name(self) -> &'static str {
        match self {
            WindowMode::Windowed => "Windowed",
            WindowMode::Borderless => "Windowed Borderless",
            WindowMode::Fullscreen => "Fullscreen",
        }
    }

    pub fn is_fullscreen_like(self) -> bool {
        matches!(self, WindowMode::Borderless | WindowMode::Fullscreen)
    }
}

/// Linux: which window system the window opens on, read once at launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowSystem {
    /// Wayland when the session has it, except X11 (XWayland) when Steam launched the game,
    /// so Steam's overlay and Steam Input controller configs can find the window.
    #[default]
    Auto,
    /// X11, through XWayland in a Wayland session.
    X11,
    Wayland,
}

#[cfg_attr(not(all(unix, not(target_os = "macos"), not(target_os = "android"))), allow(dead_code))]
impl WindowSystem {
    pub const ALL: [WindowSystem; 3] = [WindowSystem::Auto, WindowSystem::X11, WindowSystem::Wayland];

    pub fn name(self) -> &'static str {
        match self {
            WindowSystem::Auto => "Automatic",
            WindowSystem::X11 => "X11 (XWayland)",
            WindowSystem::Wayland => "Wayland",
        }
    }
}

/// Target frame rate cap for the desktop presenter.
/// Guest emulation always runs at 1x console speed (~59.83 Hz VBlank, audio synced);
/// above 60 FPS with Frame Interpolation + Vulkan GPU enabled, smooth intermediate
/// 3D frames are rendered on the fly at each present timestamp.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FpsLimit {
    Fps30,
    #[default]
    Fps60,
    Fps90,
    Fps120,
    Fps144,
    Fps165,
    Fps240,
    Uncapped,
}

impl FpsLimit {
    pub const ALL: [FpsLimit; 8] = [
        FpsLimit::Fps30,
        FpsLimit::Fps60,
        FpsLimit::Fps90,
        FpsLimit::Fps120,
        FpsLimit::Fps144,
        FpsLimit::Fps165,
        FpsLimit::Fps240,
        FpsLimit::Uncapped,
    ];

    pub fn name(self) -> &'static str {
        match self {
            FpsLimit::Fps30 => "30 FPS",
            FpsLimit::Fps60 => "60 FPS",
            FpsLimit::Fps90 => "90 FPS",
            FpsLimit::Fps120 => "120 FPS",
            FpsLimit::Fps144 => "144 FPS",
            FpsLimit::Fps165 => "165 FPS",
            FpsLimit::Fps240 => "240 FPS",
            FpsLimit::Uncapped => "Uncapped",
        }
    }

    /// Target frame rate in Hz, or `None` when uncapped.
    pub fn hz(self) -> Option<u32> {
        match self {
            FpsLimit::Fps30 => Some(30),
            FpsLimit::Fps60 => Some(60),
            FpsLimit::Fps90 => Some(90),
            FpsLimit::Fps120 => Some(120),
            FpsLimit::Fps144 => Some(144),
            FpsLimit::Fps165 => Some(165),
            FpsLimit::Fps240 => Some(240),
            FpsLimit::Uncapped => None,
        }
    }

    /// Whether this cap exceeds the 3DS's native 60 Hz VBlank rate and should
    /// use arbitrary-t replay interpolation when Frame Interpolation is enabled.
    pub fn is_high_fps(self) -> bool {
        !matches!(self, FpsLimit::Fps30 | FpsLimit::Fps60)
    }
}

/// how the screens are arranged in the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Screens {
    Stacked,
    SideBySide,
    TopOnly,
    BottomOnly,
    LargeTop,
    /// the top screen alone while the game is in play, the bottom one over
    /// it in menus, where the game is played on the bottom screen.
    #[default]
    Auto,
}

impl Screens {
    pub const ALL: [Screens; 6] = [Screens::Auto, Screens::TopOnly, Screens::LargeTop, Screens::SideBySide, Screens::Stacked, Screens::BottomOnly];

    pub fn name(self) -> &'static str {
        match self {
            Screens::Stacked => "Top over bottom (Stacked)",
            Screens::SideBySide => "Screens side by side",
            Screens::TopOnly => "Top screen only",
            Screens::BottomOnly => "Bottom screen only",
            Screens::LargeTop => "Big top screen, small bottom one",
            Screens::Auto => "Automatic 16:9 single-screen (KIU)",
        }
    }

    /// the screens shown, in play or in a menu, which only Auto tells apart.
    pub fn screens_in(self, in_play: bool) -> ScreenLayout {
        match self {
            Screens::Auto if in_play => ScreenLayout::TopOnly,
            Screens::Auto => ScreenLayout::BottomOverTop,
            other => other.screens(),
        }
    }

    pub fn screens(self) -> ScreenLayout {
        match self {
            Screens::Auto => ScreenLayout::TopOnly,
            Screens::Stacked => ScreenLayout::Stacked,
            Screens::SideBySide => ScreenLayout::SideBySide,
            Screens::TopOnly => ScreenLayout::TopOnly,
            Screens::BottomOnly => ScreenLayout::BottomOnly,
            Screens::LargeTop => ScreenLayout::LargeTop,
        }
    }

    /// the one after it, going round.
    #[allow(dead_code)]
    pub fn next(self) -> Screens {
        let at = Screens::ALL.iter().position(|&layout| layout == self).unwrap_or(0);
        Screens::ALL[(at + 1) % Screens::ALL.len()]
    }

    /// with one screen showing, the other one alone, else the same.
    #[allow(dead_code)]
    pub fn other_screen(self) -> Screens {
        match self {
            Screens::TopOnly => Screens::BottomOnly,
            Screens::BottomOnly => Screens::TopOnly,
            both => both,
        }
    }
}

/// Android screen orientation policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AndroidOrientation {
    /// Follows the chosen screen layout: Landscape normally, or Auto-rotate
    /// (allowing Portrait) when using the Stacked ("Top over bottom") layout.
    #[default]
    Auto,
    Landscape,
    Portrait,
    Sensor,
}

impl AndroidOrientation {
    pub const ALL: [AndroidOrientation; 4] = [
        AndroidOrientation::Auto,
        AndroidOrientation::Landscape,
        AndroidOrientation::Portrait,
        AndroidOrientation::Sensor,
    ];

    pub fn name(self) -> &'static str {
        match self {
            AndroidOrientation::Auto => "Auto (follows layout)",
            AndroidOrientation::Landscape => "Landscape",
            AndroidOrientation::Portrait => "Portrait (Stacked)",
            AndroidOrientation::Sensor => "Auto-rotate (Sensor)",
        }
    }

    /// Resolves to the concrete JNI orientation code sent to `UprisingActivity`:
    /// `0` = sensorLandscape, `1` = sensorPortrait, `2` = fullUser (auto-rotate).
    pub fn resolve_jni_code(self, layout: Screens) -> i32 {
        match self {
            AndroidOrientation::Auto => {
                if layout == Screens::Stacked {
                    2
                } else {
                    0
                }
            }
            AndroidOrientation::Landscape => 0,
            AndroidOrientation::Portrait => 1,
            AndroidOrientation::Sensor => 2,
        }
    }
}

/// How a second physical Android display (AYN Thor, Ayaneo Pocket DS, Retroid
/// Dual Screen Add-on, LG Dual Screen, Surface Duo, USB-C/HDMI monitor) is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecondaryDisplayMode {
    #[default]
    Off,
    /// Primary display shows Top screen; secondary physical display shows Bottom screen (+ touch).
    BottomScreen,
    /// Primary display shows Bottom screen (+ touch); secondary physical display shows Top screen.
    TopScreen,
}

impl SecondaryDisplayMode {
    pub const ALL: [SecondaryDisplayMode; 3] = [
        SecondaryDisplayMode::Off,
        SecondaryDisplayMode::BottomScreen,
        SecondaryDisplayMode::TopScreen,
    ];

    pub fn name(self) -> &'static str {
        match self {
            SecondaryDisplayMode::Off => "Single Screen",
            SecondaryDisplayMode::BottomScreen => "Dual Screen (Bottom on 2nd)",
            SecondaryDisplayMode::TopScreen => "Dual Screen (Top on 2nd)",
        }
    }

    pub fn jni_code(self) -> i32 {
        match self {
            SecondaryDisplayMode::Off => 0,
            SecondaryDisplayMode::BottomScreen => 1,
            SecondaryDisplayMode::TopScreen => 2,
        }
    }
}

/// how the screens' pixels look scaled up to the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Filter {
    #[default]
    Smooth,
    Sharp,
    Pixels,
}

impl Filter {
    pub const ALL: [Filter; 3] = [Filter::Smooth, Filter::Sharp, Filter::Pixels];

    pub fn name(self) -> &'static str {
        match self {
            Filter::Smooth => "Smooth",
            Filter::Sharp => "Sharp",
            Filter::Pixels => "Pixels",
        }
    }

    pub fn screens(self) -> zakuro_gpu::ScreenFilter {
        match self {
            Filter::Smooth => zakuro_gpu::ScreenFilter::Smooth,
            Filter::Sharp => zakuro_gpu::ScreenFilter::Sharp,
            Filter::Pixels => zakuro_gpu::ScreenFilter::Pixels,
        }
    }
}

/// the top screen's shape. a game draws into 400x240 whatever this is, so
/// anything but the console's own only looks right with a widescreen code
/// on, which makes the game draw a wider scene into those pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TopShape {
    Classic4x3,
    Console,
    Wide16x10,
    #[default]
    Wide16x9,
    Wide21x9,
    /// Dynamically matches the display / window aspect ratio (4:3 up to 21:9) so
    /// 4:3 CRTs, 19.5:9 / 20:9 / 21:9 phones, and ultrawide monitors fill edge-to-edge in 3D battles.
    MatchDisplay,
}

impl TopShape {
    pub const ALL: [TopShape; 6] = [
        TopShape::Classic4x3,
        TopShape::Console,
        TopShape::Wide16x10,
        TopShape::Wide16x9,
        TopShape::Wide21x9,
        TopShape::MatchDisplay,
    ];

    pub fn name(self) -> &'static str {
        match self {
            TopShape::Classic4x3 => "4:3 (CRT / Classic)",
            TopShape::Console => "5:3 (Original 3DS)",
            TopShape::Wide16x10 => "16:10 (Steam Deck / Widescreen)",
            TopShape::Wide16x9 => "16:9 Widescreen",
            TopShape::Wide21x9 => "21:9 Ultrawide",
            TopShape::MatchDisplay => "Match Display (Fill Screen)",
        }
    }

    /// the top screen's width at its height of 240.
    pub fn width(self) -> f32 {
        match self {
            TopShape::Classic4x3 => 240.0 * 4.0 / 3.0,
            TopShape::Console => 400.0,
            TopShape::Wide16x10 => 240.0 * 16.0 / 10.0,
            TopShape::Wide16x9 | TopShape::MatchDisplay => 240.0 * 16.0 / 9.0,
            TopShape::Wide21x9 => 560.0,
        }
    }

    /// Resolves top-screen logical width at 240p height for the given physical viewport,
    /// allowing `MatchDisplay` to fill 4:3 CRTs through 21:9 ultrawide displays edge-to-edge in battles.
    pub fn width_for_viewport(self, viewport_w: u32, viewport_h: u32) -> f32 {
        if self == TopShape::MatchDisplay && viewport_w > 0 && viewport_h > 0 {
            let aspect = viewport_w as f32 / viewport_h as f32;
            (aspect * 240.0).clamp(240.0 * 4.0 / 3.0, 560.0)
        } else {
            self.width()
        }
    }
}

/// how the top screen's 3D shows, for games that draw it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stereo3d {
    /// games draw flat, as with the console's 3D slider down.
    #[default]
    Off,
    Anaglyph,
    SideBySide,
    HalfSideBySide,
    Interlaced,
}

impl Stereo3d {
    pub const ALL: [Stereo3d; 5] = [Stereo3d::Off, Stereo3d::Anaglyph, Stereo3d::SideBySide, Stereo3d::HalfSideBySide, Stereo3d::Interlaced];

    pub fn name(self) -> &'static str {
        match self {
            Stereo3d::Off => "Off",
            Stereo3d::Anaglyph => "Red and cyan glasses",
            Stereo3d::SideBySide => "Side by side",
            Stereo3d::HalfSideBySide => "Side by side, half width",
            Stereo3d::Interlaced => "Alternate rows",
        }
    }

    pub fn mode(self) -> zakuro_gpu::StereoMode {
        match self {
            Stereo3d::Off => zakuro_gpu::StereoMode::Off,
            Stereo3d::Anaglyph => zakuro_gpu::StereoMode::Anaglyph,
            Stereo3d::SideBySide => zakuro_gpu::StereoMode::SideBySide,
            Stereo3d::HalfSideBySide => zakuro_gpu::StereoMode::HalfSideBySide,
            Stereo3d::Interlaced => zakuro_gpu::StereoMode::Interlaced,
        }
    }
}

/// the console's system language, which a title reads from cfg:u and picks
/// its localised text and files by, the codes the console numbers them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    Japanese,
    #[default]
    English,
    French,
    German,
    Italian,
    Spanish,
    ChineseSimplified,
    Korean,
    Dutch,
    Portuguese,
    Russian,
    ChineseTraditional,
}

impl Language {
    pub const ALL: [Language; 12] = [
        Language::Japanese,
        Language::English,
        Language::French,
        Language::German,
        Language::Italian,
        Language::Spanish,
        Language::ChineseSimplified,
        Language::Korean,
        Language::Dutch,
        Language::Portuguese,
        Language::Russian,
        Language::ChineseTraditional,
    ];

    /// Languages included in the Kid Icarus: Uprising USA ROM (`0004000000030100`).
    /// German (3) and Italian (4) do not exist in the USA RomFS and hit a dead-code
    /// branch in KIU USA that silences voiceovers and subtitles.
    pub const KIU_USA: [Language; 3] = [
        Language::English,
        Language::French,
        Language::Spanish,
    ];

    /// Languages included in the Kid Icarus: Uprising European ROM (`0004000000030200`).
    pub const KIU_EUR: [Language; 5] = [
        Language::English,
        Language::French,
        Language::German,
        Language::Italian,
        Language::Spanish,
    ];

    /// Languages included in the Kid Icarus: Uprising Japanese ROM (`0004000000030000`).
    pub const KIU_JPN: [Language; 1] = [Language::Japanese];

    /// Clamps any language unsupported by the USA release back to English so
    /// voiceovers and subtitles stay working.
    pub fn clamp_for_kiu_usa(self) -> Self {
        match self {
            Language::English | Language::French | Language::Spanish => self,
            _ => Language::English,
        }
    }

    /// Clamps any language unsupported by the European release back to English.
    pub fn clamp_for_kiu_eur(self) -> Self {
        match self {
            Language::English
            | Language::French
            | Language::German
            | Language::Italian
            | Language::Spanish => self,
            _ => Language::English,
        }
    }

    /// Clamps `self` according to the active KIU Title ID (3 languages for USA,
    /// 5 languages for Europe, Japanese-only for Japan).
    pub fn clamp_for_kiu_program(self, program_id: u64) -> Self {
        if program_id == kiu_common::KIU_USA_PROGRAM_ID {
            self.clamp_for_kiu_usa()
        } else if program_id == kiu_common::KIU_JPN_PROGRAM_ID {
            Language::Japanese
        } else {
            self.clamp_for_kiu_eur()
        }
    }

    /// Returns the selectable language list for the active KIU Title ID (or the
    /// full 5-language EU set before a ROM is identified).
    pub fn kiu_supported_for_program(program_id: Option<u64>) -> &'static [Language] {
        match program_id {
            Some(pid) if pid == kiu_common::KIU_USA_PROGRAM_ID => &Self::KIU_USA,
            Some(pid) if pid == kiu_common::KIU_JPN_PROGRAM_ID => &Self::KIU_JPN,
            _ => &Self::KIU_EUR,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Language::Japanese => "Japanese",
            Language::English => "English",
            Language::French => "French",
            Language::German => "German",
            Language::Italian => "Italian",
            Language::Spanish => "Spanish",
            Language::ChineseSimplified => "Chinese (Simplified)",
            Language::Korean => "Korean",
            Language::Dutch => "Dutch",
            Language::Portuguese => "Portuguese",
            Language::Russian => "Russian",
            Language::ChineseTraditional => "Chinese (Traditional)",
        }
    }

    /// the number the console's blocks give the language.
    pub fn code(self) -> u8 {
        match self {
            Language::Japanese => 0,
            Language::English => 1,
            Language::French => 2,
            Language::German => 3,
            Language::Italian => 4,
            Language::Spanish => 5,
            Language::ChineseSimplified => 6,
            Language::Korean => 7,
            Language::Dutch => 8,
            Language::Portuguese => 9,
            Language::Russian => 10,
            Language::ChineseTraditional => 11,
        }
    }
}

/// what the console's cameras see.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum CameraSource {
    /// the computer's camera, on only while a game takes pictures.
    #[default]
    Webcam,
    /// a picture from a file, a QR code's say.
    Picture,
    /// nothing, black.
    Nothing,
}

impl CameraSource {
    pub const ALL: [CameraSource; 3] = [CameraSource::Webcam, CameraSource::Picture, CameraSource::Nothing];

    pub fn name(self) -> &'static str {
        match self {
            CameraSource::Webcam => "The computer's camera",
            CameraSource::Picture => "A picture",
            CameraSource::Nothing => "Nothing",
        }
    }
}

/// How on-foot dashing, dodging, and sprinting are triggered in Kid Icarus: Uprising.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SprintMode {
    /// Original 3DS behavior: snapping the Circle Pad / WASD triggers a dash and sprint.
    #[default]
    Classic,
    /// Disables stick-flick dash; hold the dedicated Sprint / Dodge button to dash & sprint.
    HoldButton,
    /// Disables stick-flick dash; press the dedicated Sprint / Dodge button to toggle default
    /// movement between Walking and Sprinting (stays toggled until pressed again).
    #[serde(alias = "persistent_toggle")]
    ToggleButton,
}

impl SprintMode {
    pub const ALL: [SprintMode; 3] = [
        SprintMode::Classic,
        SprintMode::HoldButton,
        SprintMode::ToggleButton,
    ];

    pub fn name(self) -> &'static str {
        match self {
            SprintMode::Classic => "Classic (Stick Flick)",
            SprintMode::HoldButton => "Dedicated Button (Hold)",
            SprintMode::ToggleButton => "Dedicated Button (Toggle)",
        }
    }

    pub fn is_dedicated(self) -> bool {
        !matches!(self, SprintMode::Classic)
    }
}

/// How on-foot free camera pan & tilt behaves (independently configurable for Mouse/Keyboard,
/// Controller Right Stick, and Controller Gyro).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraPanMode {
    /// Cursor moves reticle inside KIU's box (dragging edges pans camera); hold Free Camera Pan
    /// to turn and pitch the camera directly without moving the reticle.
    #[default]
    Hold,
    /// Same box-aim default, but tapping Free Camera Pan toggles direct camera pan on/off.
    Toggle,
    /// Moving the input turns & pitches the camera directly at all times (classic PC TPS camera).
    AlwaysOn,
}

impl CameraPanMode {
    pub const ALL: [CameraPanMode; 3] = [
        CameraPanMode::Hold,
        CameraPanMode::Toggle,
        CameraPanMode::AlwaysOn,
    ];

    pub fn name(self) -> &'static str {
        match self {
            CameraPanMode::Hold => "Box Aim + Hold to Pan",
            CameraPanMode::Toggle => "Box Aim + Toggle Pan",
            CameraPanMode::AlwaysOn => "Direct Camera (Always On)",
        }
    }
}

/// Coordinate space used to map 3D controller gyroscope motion into horizontal yaw and vertical pitch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GyroSpace {
    /// Controller-local yaw + fixed roll blend (steering-wheel feel, works without accelerometer).
    #[default]
    Local,
    /// Gravity-aligned world space: horizontal aim rotates around real-world vertical gravity
    /// regardless of how tilted or upright the controller is held (falls back to Local if the
    /// controller has no accelerometer).
    Global,
}

impl GyroSpace {
    pub const ALL: [GyroSpace; 2] = [GyroSpace::Local, GyroSpace::Global];

    pub fn name(self) -> &'static str {
        match self {
            GyroSpace::Local => "Local (Controller)",
            GyroSpace::Global => "Global (World / Gravity)",
        }
    }

    #[inline]
    pub const fn to_u8(self) -> u8 {
        match self {
            GyroSpace::Local => 0,
            GyroSpace::Global => 1,
        }
    }

    #[inline]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => GyroSpace::Global,
            _ => GyroSpace::Local,
        }
    }
}

/// A bindable mouse button or scroll wheel notch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MouseBind {
    Left,
    Right,
    Middle,
    Back,       // Mouse 4 (side thumb back)
    Forward,    // Mouse 5 (side thumb forward)
    Other(u16), // Extra buttons (Mouse 6, 7, ...)
    WheelUp,
    WheelDown,
}

impl MouseBind {
    pub fn from_winit(button: MouseButton) -> Self {
        match button {
            MouseButton::Left => MouseBind::Left,
            MouseButton::Right => MouseBind::Right,
            MouseButton::Middle => MouseBind::Middle,
            MouseButton::Back => MouseBind::Back,
            MouseButton::Forward => MouseBind::Forward,
            MouseButton::Other(n) => MouseBind::Other(n),
        }
    }

    pub const fn is_wheel(self) -> bool {
        matches!(self, MouseBind::WheelUp | MouseBind::WheelDown)
    }

    pub fn serialize_token(self) -> String {
        match self {
            MouseBind::Left => "MouseLeft".to_owned(),
            MouseBind::Right => "MouseRight".to_owned(),
            MouseBind::Middle => "MouseMiddle".to_owned(),
            MouseBind::Back => "MouseBack".to_owned(),
            MouseBind::Forward => "MouseForward".to_owned(),
            MouseBind::WheelUp => "MouseWheelUp".to_owned(),
            MouseBind::WheelDown => "MouseWheelDown".to_owned(),
            MouseBind::Other(n) => format!("MouseOther{n}"),
        }
    }

    pub fn parse_token(s: &str) -> Result<Option<Self>, String> {
        match s {
            "MouseLeft" => Ok(Some(MouseBind::Left)),
            "MouseRight" => Ok(Some(MouseBind::Right)),
            "MouseMiddle" => Ok(Some(MouseBind::Middle)),
            "MouseBack" => Ok(Some(MouseBind::Back)),
            "MouseForward" => Ok(Some(MouseBind::Forward)),
            "MouseWheelUp" => Ok(Some(MouseBind::WheelUp)),
            "MouseWheelDown" => Ok(Some(MouseBind::WheelDown)),
            other => {
                if let Some(rest) = other.strip_prefix("MouseOther") {
                    let n = rest
                        .parse::<u16>()
                        .map_err(|_| format!("invalid mouse button binding `{other}`"))?;
                    Ok(Some(MouseBind::Other(n)))
                } else {
                    Ok(None)
                }
            }
        }
    }
}

/// Side-agnostic keyboard modifier family used inside multi-key combos
/// (e.g. `Ctrl + Scroll Up` matches either Left Ctrl or Right Ctrl).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ModifierKey {
    Ctrl,
    Shift,
    Alt,
    Super,
}

impl ModifierKey {
    pub const fn from_key_code(code: KeyCode) -> Option<Self> {
        match code {
            KeyCode::ControlLeft | KeyCode::ControlRight => Some(ModifierKey::Ctrl),
            KeyCode::ShiftLeft | KeyCode::ShiftRight => Some(ModifierKey::Shift),
            KeyCode::AltLeft | KeyCode::AltRight => Some(ModifierKey::Alt),
            KeyCode::SuperLeft | KeyCode::SuperRight => Some(ModifierKey::Super),
            _ => None,
        }
    }

    pub const fn left_key(self) -> KeyCode {
        match self {
            ModifierKey::Ctrl => KeyCode::ControlLeft,
            ModifierKey::Shift => KeyCode::ShiftLeft,
            ModifierKey::Alt => KeyCode::AltLeft,
            ModifierKey::Super => KeyCode::SuperLeft,
        }
    }

    pub const fn matches_key(self, code: KeyCode) -> bool {
        match (self, code) {
            (ModifierKey::Ctrl, KeyCode::ControlLeft | KeyCode::ControlRight)
            | (ModifierKey::Shift, KeyCode::ShiftLeft | KeyCode::ShiftRight)
            | (ModifierKey::Alt, KeyCode::AltLeft | KeyCode::AltRight)
            | (ModifierKey::Super, KeyCode::SuperLeft | KeyCode::SuperRight) => true,
            _ => false,
        }
    }

    pub fn matches_modifiers(self, mods: ModifiersState) -> bool {
        match self {
            ModifierKey::Ctrl => mods.control_key(),
            ModifierKey::Shift => mods.shift_key(),
            ModifierKey::Alt => mods.alt_key(),
            ModifierKey::Super => mods.super_key(),
        }
    }

    pub const fn as_token(self) -> &'static str {
        match self {
            ModifierKey::Ctrl => "Ctrl",
            ModifierKey::Shift => "Shift",
            ModifierKey::Alt => "Alt",
            ModifierKey::Super => "Super",
        }
    }

    pub fn parse_token(s: &str) -> Option<Self> {
        match s {
            "Ctrl" | "Control" => Some(ModifierKey::Ctrl),
            "Shift" => Some(ModifierKey::Shift),
            "Alt" => Some(ModifierKey::Alt),
            "Super" | "Meta" | "Cmd" | "Win" => Some(ModifierKey::Super),
            _ => None,
        }
    }
}

/// A single component of a [`KeyBind`] (modifier family, physical key, or mouse button/wheel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InputAtom {
    Mod(ModifierKey),
    Key(KeyCode),
    Mouse(MouseBind),
}

impl InputAtom {
    pub const fn is_wheel(self) -> bool {
        matches!(self, InputAtom::Mouse(mb) if mb.is_wheel())
    }

    pub const fn is_modifier(self) -> bool {
        match self {
            InputAtom::Mod(_) => true,
            InputAtom::Key(code) => ModifierKey::from_key_code(code).is_some(),
            InputAtom::Mouse(_) => false,
        }
    }

    /// Normalizes side-specific modifier keys (`ControlLeft`, `ShiftRight`, …) to their
    /// side-agnostic [`ModifierKey`] for multi-key combos.
    pub const fn normalize_for_combo(self) -> Self {
        match self {
            InputAtom::Key(code) => match ModifierKey::from_key_code(code) {
                Some(m) => InputAtom::Mod(m),
                None => InputAtom::Key(code),
            },
            other => other,
        }
    }

    /// Whether `self` matches/covers `other` (including `Mod(Ctrl)` covering `ControlLeft`/`ControlRight`).
    pub const fn covers(self, other: InputAtom) -> bool {
        match (self, other) {
            (InputAtom::Mod(a), InputAtom::Mod(b)) => a as u8 == b as u8,
            (InputAtom::Mod(m), InputAtom::Key(code)) => m.matches_key(code),
            (InputAtom::Key(a), InputAtom::Key(b)) => a as u32 == b as u32,
            (InputAtom::Mouse(a), InputAtom::Mouse(b)) => match (a, b) {
                (MouseBind::Left, MouseBind::Left)
                | (MouseBind::Right, MouseBind::Right)
                | (MouseBind::Middle, MouseBind::Middle)
                | (MouseBind::Back, MouseBind::Back)
                | (MouseBind::Forward, MouseBind::Forward)
                | (MouseBind::WheelUp, MouseBind::WheelUp)
                | (MouseBind::WheelDown, MouseBind::WheelDown) => true,
                (MouseBind::Other(x), MouseBind::Other(y)) => x == y,
                _ => false,
            },
            _ => false,
        }
    }

    /// Canonical sort order inside a combo: modifiers first (`Ctrl, Shift, Alt, Super`),
    /// then physical keys, then mouse buttons, then scroll wheel notches last.
    fn canonical_order(self) -> (u8, u32) {
        match self {
            InputAtom::Mod(m) => (0, m as u32),
            InputAtom::Key(code) => (1, code as u32),
            InputAtom::Mouse(mb) if !mb.is_wheel() => (
                2,
                match mb {
                    MouseBind::Left => 0,
                    MouseBind::Right => 1,
                    MouseBind::Middle => 2,
                    MouseBind::Back => 3,
                    MouseBind::Forward => 4,
                    MouseBind::Other(n) => 100 + n as u32,
                    MouseBind::WheelUp | MouseBind::WheelDown => unreachable!(),
                },
            ),
            InputAtom::Mouse(MouseBind::WheelUp) => (3, 0),
            InputAtom::Mouse(MouseBind::WheelDown) => (3, 1),
            InputAtom::Mouse(_) => unreachable!(),
        }
    }

    pub fn is_held(self, held_keys: &[KeyCode], held_mouse: &[MouseBind], modifiers: ModifiersState) -> bool {
        match self {
            InputAtom::Mod(m) => {
                m.matches_modifiers(modifiers) || held_keys.iter().any(|&code| m.matches_key(code))
            }
            InputAtom::Key(code) => held_keys.contains(&code),
            InputAtom::Mouse(mb) => !mb.is_wheel() && held_mouse.contains(&mb),
        }
    }

    fn serialize_token(self) -> Result<String, String> {
        match self {
            InputAtom::Mod(m) => Ok(m.as_token().to_owned()),
            InputAtom::Mouse(mb) => Ok(mb.serialize_token()),
            InputAtom::Key(code) => match toml::Value::try_from(code) {
                Ok(toml::Value::String(s)) => Ok(s),
                Ok(_) => Err("key code did not serialize as string".to_owned()),
                Err(e) => Err(e.to_string()),
            },
        }
    }

    fn parse_token(s: &str) -> Result<Self, String> {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return Err("empty input token in binding".to_owned());
        }
        if let Some(m) = ModifierKey::parse_token(trimmed) {
            return Ok(InputAtom::Mod(m));
        }
        if let Some(mb) = MouseBind::parse_token(trimmed)? {
            return Ok(InputAtom::Mouse(mb));
        }
        KeyCode::deserialize(trimmed.into_deserializer())
            .map(InputAtom::Key)
            .map_err(|e: serde::de::value::Error| e.to_string())
    }
}

/// Maximum number of simultaneous keys/buttons in a single combo binding.
pub const MAX_COMBO_PARTS: usize = 4;

const COMBO_PAD: InputAtom = InputAtom::Mod(ModifierKey::Ctrl);

/// A keyboard key, mouse button / scroll wheel notch, multi-key combo, or `Unbound`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyBind {
    Key(KeyCode),
    Mouse(MouseBind),
    /// Multi-key / modifier combo of `2..=MAX_COMBO_PARTS` canonically ordered atoms
    /// (e.g. `Ctrl + Scroll Up`, `Shift + E`, `Q + E`).
    Combo {
        parts: [InputAtom; MAX_COMBO_PARTS],
        len: u8,
    },
    Unbound,
}

impl KeyBind {
    /// Builds a canonical [`KeyBind`] from raw atoms (deduplicating, sorting, and collapsing
    /// 0 atoms to `Unbound` and 1 atom to `Key`/`Mouse`).
    pub fn from_atoms(raw: &[InputAtom]) -> Self {
        let mut buf = [COMBO_PAD; MAX_COMBO_PARTS];
        let mut len = 0usize;
        for &atom in raw {
            if len >= MAX_COMBO_PARTS {
                break;
            }
            // Skip duplicate or already-covered atoms (e.g. `ControlLeft` when `Mod(Ctrl)` is present).
            if buf[..len].iter().any(|&existing| existing.covers(atom)) {
                continue;
            }
            // If `Mod(m)` arrives after a side-specific `Key(ControlLeft)`, upgrade that slot in place.
            if let Some(pos) = buf[..len].iter().position(|&existing| atom.covers(existing)) {
                buf[pos] = atom;
                continue;
            }
            buf[len] = atom;
            len += 1;
        }
        buf[..len].sort_by_key(|a| a.canonical_order());
        match len {
            0 => KeyBind::Unbound,
            1 => match buf[0] {
                InputAtom::Key(code) => KeyBind::Key(code),
                InputAtom::Mouse(mb) => KeyBind::Mouse(mb),
                InputAtom::Mod(m) => KeyBind::Key(m.left_key()),
            },
            n => KeyBind::Combo { parts: buf, len: n as u8 },
        }
    }

    /// Builds a [`KeyBind`] from live rebinding capture: single modifier keys stay side-specific
    /// (e.g. `ShiftLeft`), while multi-key chords normalize modifier keys (`Ctrl`, `Shift`, `Alt`, `Super`).
    pub fn from_capture(raw: &[InputAtom]) -> Self {
        if raw.len() <= 1 {
            return Self::from_atoms(raw);
        }
        let mut normalized = [COMBO_PAD; MAX_COMBO_PARTS];
        let mut count = 0usize;
        for &atom in raw {
            let norm = atom.normalize_for_combo();
            if normalized[..count].iter().any(|&existing| existing.covers(norm)) {
                continue;
            }
            if count < MAX_COMBO_PARTS {
                normalized[count] = norm;
                count += 1;
            }
        }
        // If two same-family modifiers collapsed to a single modifier (e.g. ControlLeft + ControlRight),
        // preserve the first physical key rather than a 1-atom Mod.
        if count == 1 {
            return Self::from_atoms(&raw[..1]);
        }
        Self::from_atoms(&normalized[..count])
    }

    /// Convenience constructor for a multi-key combo binding.
    pub fn combo<const N: usize>(atoms: [InputAtom; N]) -> Self {
        Self::from_atoms(&atoms)
    }

    pub const fn len(self) -> usize {
        match self {
            KeyBind::Unbound => 0,
            KeyBind::Key(_) | KeyBind::Mouse(_) => 1,
            KeyBind::Combo { len, .. } => len as usize,
        }
    }

    pub const fn is_combo(self) -> bool {
        matches!(self, KeyBind::Combo { .. })
    }

    /// Returns `(parts_array, active_len)` without heap allocation.
    pub const fn atoms(self) -> ([InputAtom; MAX_COMBO_PARTS], usize) {
        match self {
            KeyBind::Unbound => ([COMBO_PAD; MAX_COMBO_PARTS], 0),
            KeyBind::Key(code) => ([InputAtom::Key(code), COMBO_PAD, COMBO_PAD, COMBO_PAD], 1),
            KeyBind::Mouse(mb) => ([InputAtom::Mouse(mb), COMBO_PAD, COMBO_PAD, COMBO_PAD], 1),
            KeyBind::Combo { parts, len } => (parts, len as usize),
        }
    }

    /// Returns the scroll wheel direction if this binding triggers on a scroll wheel notch.
    pub fn wheel_part(self) -> Option<MouseBind> {
        let (parts, len) = self.atoms();
        for &atom in &parts[..len] {
            if let InputAtom::Mouse(mb) = atom {
                if mb.is_wheel() {
                    return Some(mb);
                }
            }
        }
        None
    }

    pub fn has_wheel(self) -> bool {
        self.wheel_part().is_some()
    }

    /// Whether every atom of `other` is covered by an atom of `self`.
    pub fn covers(self, other: KeyBind) -> bool {
        let (self_parts, self_len) = self.atoms();
        let (other_parts, other_len) = other.atoms();
        if other_len == 0 || self_len < other_len {
            return false;
        }
        other_parts[..other_len]
            .iter()
            .all(|&o| self_parts[..self_len].iter().any(|&s| s.covers(o)))
    }

    /// Whether any atom in `self` covers `target`.
    pub fn contains_atom(self, target: InputAtom) -> bool {
        let (parts, len) = self.atoms();
        parts[..len].iter().any(|&a| a.covers(target))
    }

    /// Whether all atoms of this non-wheel binding are currently held.
    pub fn is_satisfied_held(
        self,
        held_keys: &[KeyCode],
        held_mouse: &[MouseBind],
        modifiers: ModifiersState,
    ) -> bool {
        let (parts, len) = self.atoms();
        if len == 0 || self.has_wheel() {
            return false;
        }
        parts[..len]
            .iter()
            .all(|&atom| atom.is_held(held_keys, held_mouse, modifiers))
    }

    /// Whether no extra OS/overlay command modifiers (`Alt`, `Ctrl`, `Super`) are held
    /// outside those explicitly included in this binding. Used for UI/screen shortcut
    /// bindings (like `F2` classic bottom screen) so overlay combos such as `Alt+F2`
    /// don't accidentally fire unmodified shortcuts while user-defined modifier combos still work.
    pub fn has_no_extra_cmd_modifiers(self, modifiers: ModifiersState) -> bool {
        let (parts, len) = self.atoms();
        let active = &parts[..len];
        let wants_alt = active
            .iter()
            .any(|&a| matches!(a, InputAtom::Key(KeyCode::AltLeft | KeyCode::AltRight)));
        let wants_ctrl = active
            .iter()
            .any(|&a| matches!(a, InputAtom::Key(KeyCode::ControlLeft | KeyCode::ControlRight)));
        let wants_super = active
            .iter()
            .any(|&a| matches!(a, InputAtom::Key(KeyCode::SuperLeft | KeyCode::SuperRight)));
        (!modifiers.alt_key() || wants_alt)
            && (!modifiers.control_key() || wants_ctrl)
            && (!modifiers.super_key() || wants_super)
    }

    /// Whether this wheel binding fires for `wheel` given the currently held keys/mouse buttons.
    pub fn is_satisfied_wheel(
        self,
        wheel: MouseBind,
        held_keys: &[KeyCode],
        held_mouse: &[MouseBind],
        modifiers: ModifiersState,
    ) -> bool {
        if self.wheel_part() != Some(wheel) {
            return false;
        }
        let (parts, len) = self.atoms();
        parts[..len]
            .iter()
            .filter(|&&atom| !atom.is_wheel())
            .all(|&atom| atom.is_held(held_keys, held_mouse, modifiers))
    }
}

impl From<KeyCode> for KeyBind {
    fn from(code: KeyCode) -> Self {
        KeyBind::Key(code)
    }
}

impl From<MouseBind> for KeyBind {
    fn from(mouse: MouseBind) -> Self {
        KeyBind::Mouse(mouse)
    }
}

impl Serialize for KeyBind {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match *self {
            KeyBind::Key(code) => code.serialize(serializer),
            KeyBind::Mouse(mb) => serializer.serialize_str(&mb.serialize_token()),
            KeyBind::Combo { parts, len } => {
                let mut tokens = Vec::with_capacity(len as usize);
                for &atom in &parts[..len as usize] {
                    let tok = atom.serialize_token().map_err(serde::ser::Error::custom)?;
                    tokens.push(tok);
                }
                serializer.serialize_str(&tokens.join("+"))
            }
            KeyBind::Unbound => serializer.serialize_str("Unbound"),
        }
    }
}

impl<'de> Deserialize<'de> for KeyBind {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        let trimmed = s.trim();
        if trimmed == "Unbound" {
            return Ok(KeyBind::Unbound);
        }
        if !trimmed.contains('+') {
            if let Some(mb) = MouseBind::parse_token(trimmed).map_err(serde::de::Error::custom)? {
                return Ok(KeyBind::Mouse(mb));
            }
            if let Some(m) = ModifierKey::parse_token(trimmed) {
                return Ok(KeyBind::Key(m.left_key()));
            }
            return KeyCode::deserialize(trimmed.into_deserializer()).map(KeyBind::Key);
        }
        let mut atoms = Vec::new();
        let mut wheel_count = 0usize;
        for part in trimmed.split('+') {
            let atom = InputAtom::parse_token(part).map_err(serde::de::Error::custom)?;
            if atom.is_wheel() {
                wheel_count += 1;
                if wheel_count > 1 {
                    return Err(serde::de::Error::custom(format!(
                        "combo binding `{s}` cannot combine multiple scroll wheel directions"
                    )));
                }
            }
            atoms.push(atom);
        }
        if atoms.len() > MAX_COMBO_PARTS {
            return Err(serde::de::Error::custom(format!(
                "combo binding `{s}` exceeds maximum of {MAX_COMBO_PARTS} inputs"
            )));
        }
        Ok(KeyBind::from_atoms(&atoms))
    }
}

/// the keys (or mouse buttons / scroll wheel notches / multi-key combos) the console's
/// buttons, circle pad, C-stick, and camera controls are on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Keys {
    pub a: KeyBind,
    pub b: KeyBind,
    pub x: KeyBind,
    pub y: KeyBind,
    pub l: KeyBind,
    pub r: KeyBind,
    pub start: KeyBind,
    pub select: KeyBind,
    pub up: KeyBind,
    pub down: KeyBind,
    pub left: KeyBind,
    pub right: KeyBind,
    pub circle_up: KeyBind,
    pub circle_down: KeyBind,
    pub circle_left: KeyBind,
    pub circle_right: KeyBind,
    pub zl: KeyBind,
    pub zr: KeyBind,
    pub c_up: KeyBind,
    pub c_down: KeyBind,
    pub c_left: KeyBind,
    pub c_right: KeyBind,
    /// Toggle the classic 3DS bottom screen overlay (default F2).
    pub toggle_bottom: KeyBind,
    /// Dedicated on-foot Sprint / Dodge binding when `sprint_mode` is Hold or Toggle (default Left Shift).
    pub sprint: KeyBind,
    /// Hold to pan/tilt the on-foot camera freely without centering, swinging, or firing (default Right Click).
    pub free_camera: KeyBind,
    /// Dedicated behind-Pit camera level & center (default Middle Click).
    pub center_camera: KeyBind,
    /// Step the Land Battle camera closer to Pit (default Ctrl + Scroll Up).
    pub camera_zoom_in: KeyBind,
    /// Step the Land Battle camera farther from Pit (default Ctrl + Scroll Down).
    pub camera_zoom_out: KeyBind,
    /// Smoothly slide Together live-match team healthbar strips off/on screen (default Tab).
    pub toggle_team_bars: KeyBind,
    /// Leave a vehicle (Exo Tank, Cherubot, Aether Ring) by tapping its Dismount touch
    /// button (default F). Only acts while in a vehicle.
    pub exit_vehicle: KeyBind,
    /// A vehicle's special action (dash, jump / hover, shield) by tapping its touch
    /// button (default Left Shift). Only acts while in a vehicle.
    pub vehicle_special: KeyBind,
    /// Dedicated Tap Dodge binding for Land Battles (dash/dodge flick) and Air Battles
    /// (barrel roll), default Left Ctrl.
    pub dodge: KeyBind,
}

impl Default for Keys {
    fn default() -> Self {
        // laid out for Kid Icarus Uprising, whose port this is: the left hand
        // on WASD with the powers and the camera around it, the right on the
        // mouse, which fires and aims; 1, 2 and 3 pick how the mouse aims
        Keys {
            a: KeyBind::Key(KeyCode::Enter),
            b: KeyBind::Key(KeyCode::Backspace),
            x: KeyBind::Key(KeyCode::KeyX),
            y: KeyBind::Key(KeyCode::KeyT),
            l: KeyBind::Mouse(MouseBind::Left),
            r: KeyBind::Key(KeyCode::KeyR),
            start: KeyBind::Key(KeyCode::KeyP),
            select: KeyBind::Key(KeyCode::KeyM),
            up: KeyBind::Key(KeyCode::KeyC),
            down: KeyBind::Key(KeyCode::KeyF),
            left: KeyBind::Key(KeyCode::KeyQ),
            right: KeyBind::Key(KeyCode::KeyE),
            circle_up: KeyBind::Key(KeyCode::KeyW),
            circle_down: KeyBind::Key(KeyCode::KeyS),
            circle_left: KeyBind::Key(KeyCode::KeyA),
            circle_right: KeyBind::Key(KeyCode::KeyD),
            zl: KeyBind::Key(KeyCode::Space),
            zr: KeyBind::Key(KeyCode::KeyB),
            c_up: KeyBind::Key(KeyCode::Numpad8),
            c_down: KeyBind::Key(KeyCode::Numpad2),
            c_left: KeyBind::Key(KeyCode::Numpad4),
            c_right: KeyBind::Key(KeyCode::Numpad6),
            toggle_bottom: KeyBind::Key(KeyCode::F2),
            sprint: KeyBind::Key(KeyCode::ShiftLeft),
            free_camera: KeyBind::Mouse(MouseBind::Right),
            center_camera: KeyBind::Mouse(MouseBind::Middle),
            camera_zoom_in: KeyBind::combo([
                InputAtom::Mod(ModifierKey::Ctrl),
                InputAtom::Mouse(MouseBind::WheelUp),
            ]),
            camera_zoom_out: KeyBind::combo([
                InputAtom::Mod(ModifierKey::Ctrl),
                InputAtom::Mouse(MouseBind::WheelDown),
            ]),
            toggle_team_bars: KeyBind::Key(KeyCode::Tab),
            exit_vehicle: KeyBind::Key(KeyCode::KeyF),
            vehicle_special: KeyBind::Key(KeyCode::ShiftLeft),
            dodge: KeyBind::Key(KeyCode::ControlLeft),
        }
    }
}

impl Keys {
    /// All 32 configured bindings (indices match [`Self::all_mut`]).
    pub fn all(&self) -> [KeyBind; 32] {
        [
            self.a,
            self.b,
            self.x,
            self.y,
            self.l,
            self.r,
            self.start,
            self.select,
            self.up,
            self.down,
            self.left,
            self.right,
            self.circle_up,
            self.circle_down,
            self.circle_left,
            self.circle_right,
            self.zl,
            self.zr,
            self.c_up,
            self.c_down,
            self.c_left,
            self.c_right,
            self.toggle_bottom,
            self.sprint,
            self.free_camera,
            self.center_camera,
            self.camera_zoom_in,
            self.camera_zoom_out,
            self.toggle_team_bars,
            self.exit_vehicle,
            self.vehicle_special,
            self.dodge,
        ]
    }

    /// Iterates configured bindings active in the current context (skips Land Battle camera
    /// zoom slots `26..=27` when `include_zoom` is `false`, and vehicle action slots `29..=30`
    /// when `include_vehicle` is `false`).
    pub fn active_slots_in(
        &self,
        include_zoom: bool,
        include_vehicle: bool,
    ) -> impl Iterator<Item = KeyBind> {
        self.all()
            .into_iter()
            .enumerate()
            .filter(move |&(i, _)| {
                (include_zoom || (i != 26 && i != 27))
                    && (include_vehicle || (i != 29 && i != 30))
            })
            .map(|(_, b)| b)
    }

    /// Iterates configured bindings active outside vehicles (skips Land Battle camera zoom
    /// slots `26..=27` when `include_zoom` is `false` and vehicle-only slots `29..=30`).
    pub fn active_slots(&self, include_zoom: bool) -> impl Iterator<Item = KeyBind> {
        self.active_slots_in(include_zoom, false)
    }

    /// whether any non-camera console action active in the current context is bound to `bind`.
    pub fn binds_non_camera_in(&self, bind: impl Into<KeyBind>, include_vehicle: bool) -> bool {
        let target = bind.into();
        if target == KeyBind::Unbound {
            return false;
        }
        self.all()[..24].contains(&target)
            || self.dodge == target
            || (include_vehicle && (self.exit_vehicle == target || self.vehicle_special == target))
    }

    /// whether any non-camera console action (buttons, sticks, sprint, toggle bottom) is bound to `bind`.
    pub fn binds_non_camera(&self, bind: impl Into<KeyBind>) -> bool {
        self.binds_non_camera_in(bind, false)
    }

    /// whether any console or camera action is bound to `bind` (a keyboard key, mouse button/wheel, or combo).
    pub fn binds(&self, bind: impl Into<KeyBind>) -> bool {
        let target = bind.into();
        if target == KeyBind::Unbound {
            return false;
        }
        self.all().contains(&target)
    }

    /// whether any non-Together gameplay or camera binding (excluding `toggle_team_bars`, which only
    /// acts inside live Together matches) uses `bind`. Keeps Solo `Tab` fast-forward working by default.
    pub fn binds_outside_together_match(&self, bind: impl Into<KeyBind>) -> bool {
        let target = bind.into();
        if target == KeyBind::Unbound {
            return false;
        }
        self.all()[..28].contains(&target)
            || self.exit_vehicle == target
            || self.vehicle_special == target
            || self.dodge == target
    }

    /// Whether `bind` is strictly shadowed by a longer, currently satisfied non-wheel binding.
    pub fn is_shadowed_held_in(
        &self,
        bind: KeyBind,
        held_keys: &[KeyCode],
        held_mouse: &[MouseBind],
        modifiers: ModifiersState,
        include_zoom: bool,
        include_vehicle: bool,
    ) -> bool {
        if bind == KeyBind::Unbound {
            return false;
        }
        self.active_slots_in(include_zoom, include_vehicle).any(|other| {
            other.len() > bind.len()
                && other.covers(bind)
                && other.is_satisfied_held(held_keys, held_mouse, modifiers)
        })
    }

    /// Whether non-wheel binding `bind` is currently satisfied and not shadowed by a longer combo.
    pub fn is_active_held_in(
        &self,
        bind: KeyBind,
        held_keys: &[KeyCode],
        held_mouse: &[MouseBind],
        modifiers: ModifiersState,
        include_zoom: bool,
        include_vehicle: bool,
    ) -> bool {
        bind.is_satisfied_held(held_keys, held_mouse, modifiers)
            && !self.is_shadowed_held_in(
                bind,
                held_keys,
                held_mouse,
                modifiers,
                include_zoom,
                include_vehicle,
            )
    }

    /// Whether non-wheel binding `bind` is currently satisfied and not shadowed by a longer combo.
    pub fn is_active_held(
        &self,
        bind: KeyBind,
        held_keys: &[KeyCode],
        held_mouse: &[MouseBind],
        modifiers: ModifiersState,
        include_zoom: bool,
    ) -> bool {
        self.is_active_held_in(bind, held_keys, held_mouse, modifiers, include_zoom, false)
    }

    /// Whether any non-camera binding active in the current context containing `trigger` is
    /// currently satisfied (non-wheel).
    pub fn matches_non_camera_held_in(
        &self,
        trigger: InputAtom,
        held_keys: &[KeyCode],
        held_mouse: &[MouseBind],
        modifiers: ModifiersState,
        include_vehicle: bool,
    ) -> bool {
        let base = self.all()[..24].iter().any(|&b| {
            b.contains_atom(trigger) && b.is_satisfied_held(held_keys, held_mouse, modifiers)
        });
        base || (self.dodge.contains_atom(trigger)
            && self.dodge.is_satisfied_held(held_keys, held_mouse, modifiers))
            || (include_vehicle
                && [self.exit_vehicle, self.vehicle_special].iter().any(|&b| {
                    b.contains_atom(trigger) && b.is_satisfied_held(held_keys, held_mouse, modifiers)
                }))
    }

    /// Whether any non-camera binding containing `trigger` is currently satisfied (non-wheel).
    pub fn matches_non_camera_held(
        &self,
        trigger: InputAtom,
        held_keys: &[KeyCode],
        held_mouse: &[MouseBind],
        modifiers: ModifiersState,
    ) -> bool {
        self.matches_non_camera_held_in(trigger, held_keys, held_mouse, modifiers, false)
    }

    /// Whether any binding active in the current context containing `trigger` is currently satisfied (non-wheel).
    pub fn matches_any_held_in(
        &self,
        trigger: InputAtom,
        held_keys: &[KeyCode],
        held_mouse: &[MouseBind],
        modifiers: ModifiersState,
        include_zoom: bool,
        include_vehicle: bool,
    ) -> bool {
        self.active_slots_in(include_zoom, include_vehicle).any(|b| {
            b.contains_atom(trigger) && b.is_satisfied_held(held_keys, held_mouse, modifiers)
        })
    }

    /// Whether any binding (optionally including Land Battle zoom) containing `trigger` is
    /// currently satisfied (non-wheel).
    pub fn matches_any_held(
        &self,
        trigger: InputAtom,
        held_keys: &[KeyCode],
        held_mouse: &[MouseBind],
        modifiers: ModifiersState,
        include_zoom: bool,
    ) -> bool {
        self.matches_any_held_in(trigger, held_keys, held_mouse, modifiers, include_zoom, false)
    }

    /// Whether any multi-key combo (`len >= 2`) containing `trigger` is currently satisfied (non-wheel).
    pub fn matches_combo_held(
        &self,
        trigger: InputAtom,
        held_keys: &[KeyCode],
        held_mouse: &[MouseBind],
        modifiers: ModifiersState,
        include_zoom: bool,
    ) -> bool {
        self.active_slots(include_zoom).any(|b| {
            b.is_combo()
                && b.contains_atom(trigger)
                && b.is_satisfied_held(held_keys, held_mouse, modifiers)
        })
    }

    /// Whether wheel binding `bind` is satisfied for `wheel` and not shadowed by a longer wheel combo.
    pub fn is_active_wheel_in(
        &self,
        bind: KeyBind,
        wheel: MouseBind,
        held_keys: &[KeyCode],
        held_mouse: &[MouseBind],
        modifiers: ModifiersState,
        include_zoom: bool,
        include_vehicle: bool,
    ) -> bool {
        if !bind.is_satisfied_wheel(wheel, held_keys, held_mouse, modifiers) {
            return false;
        }
        !self.active_slots_in(include_zoom, include_vehicle).any(|other| {
            other.len() > bind.len()
                && other.covers(bind)
                && other.is_satisfied_wheel(wheel, held_keys, held_mouse, modifiers)
        })
    }

    /// Whether wheel binding `bind` is satisfied for `wheel` and not shadowed by a longer wheel combo.
    pub fn is_active_wheel(
        &self,
        bind: KeyBind,
        wheel: MouseBind,
        held_keys: &[KeyCode],
        held_mouse: &[MouseBind],
        modifiers: ModifiersState,
        include_zoom: bool,
    ) -> bool {
        self.is_active_wheel_in(bind, wheel, held_keys, held_mouse, modifiers, include_zoom, false)
    }

    /// Whether any binding active in the current context fires on `wheel`.
    pub fn matches_any_wheel_in(
        &self,
        wheel: MouseBind,
        held_keys: &[KeyCode],
        held_mouse: &[MouseBind],
        modifiers: ModifiersState,
        include_zoom: bool,
        include_vehicle: bool,
    ) -> bool {
        self.active_slots_in(include_zoom, include_vehicle)
            .any(|b| b.is_satisfied_wheel(wheel, held_keys, held_mouse, modifiers))
    }

    /// Whether any binding (optionally including Land Battle zoom) fires on `wheel`.
    pub fn matches_any_wheel(
        &self,
        wheel: MouseBind,
        held_keys: &[KeyCode],
        held_mouse: &[MouseBind],
        modifiers: ModifiersState,
        include_zoom: bool,
    ) -> bool {
        self.matches_any_wheel_in(wheel, held_keys, held_mouse, modifiers, include_zoom, false)
    }

    /// every binding with the name it goes by, to show and change them.
    pub fn all_mut(&mut self) -> [(&'static str, &mut KeyBind); 32] {
        [
            ("A", &mut self.a),
            ("B", &mut self.b),
            ("X", &mut self.x),
            ("Y", &mut self.y),
            ("L", &mut self.l),
            ("R", &mut self.r),
            ("Start", &mut self.start),
            ("Select", &mut self.select),
            ("D-pad up", &mut self.up),
            ("D-pad down", &mut self.down),
            ("D-pad left", &mut self.left),
            ("D-pad right", &mut self.right),
            ("Circle pad up", &mut self.circle_up),
            ("Circle pad down", &mut self.circle_down),
            ("Circle pad left", &mut self.circle_left),
            ("Circle pad right", &mut self.circle_right),
            ("ZL", &mut self.zl),
            ("ZR", &mut self.zr),
            ("C-stick up", &mut self.c_up),
            ("C-stick down", &mut self.c_down),
            ("C-stick left", &mut self.c_left),
            ("C-stick right", &mut self.c_right),
            ("Toggle bottom screen", &mut self.toggle_bottom),
            ("Sprint / Dodge", &mut self.sprint),
            ("Free camera pan", &mut self.free_camera),
            ("Center camera", &mut self.center_camera),
            ("Camera zoom in", &mut self.camera_zoom_in),
            ("Camera zoom out", &mut self.camera_zoom_out),
            ("Toggle match team bars", &mut self.toggle_team_bars),
            ("Exit vehicle", &mut self.exit_vehicle),
            ("Vehicle special", &mut self.vehicle_special),
            ("Tap dodge", &mut self.dodge),
        ]
    }

    /// Whether keyboard/mouse binding `index` (matching [`Self::all_mut`]) is optional and can be cleared to `Unbound`.
    pub const fn is_optional(index: usize) -> bool {
        matches!(index, 16 | 17 | 23 | 24 | 25 | 26 | 27 | 28 | 29 | 30 | 31)
    }

    /// Rebinds action `index` (matching [`Self::all_mut`]) to `bind`.
    ///
    /// Preserves all other bindings so multiple actions (such as `Confirm (A)` and
    /// `Sprint / Dodge`) can intentionally share the same key, mouse button, or combo.
    pub fn rebind(&mut self, index: usize, bind: KeyBind) {
        let mut all = self.all_mut();
        if let Some((_, slot)) = all.get_mut(index) {
            **slot = bind;
        }
    }

    /// Action-first Kid Icarus movement & combat keyboard bindings `(index_in_all_mut, label)`.
    pub const KIU_COMBAT_ACTIONS: [(usize, &'static str); 18] = [
        (12, "Move Forward (Circle Up)"),
        (13, "Move Backward (Circle Down)"),
        (14, "Move Left (Circle Left)"),
        (15, "Move Right (Circle Right)"),
        (23, "Sprint / Dodge"),
        (31, "Tap Dodge (Land)"),
        (4, "Fire / Attack (L)"),
        (16, "Fire / Attack Alt (ZL)"),
        (5, "Z-Target / Level Camera (R)"),
        (24, "Free Camera Pan (Hold)"),
        (25, "Center Camera"),
        (26, "Camera Zoom In (Land)"),
        (27, "Camera Zoom Out (Land)"),
        (3, "Center Reticle (Y)"),
        (8, "Alt Fire / D-Pad Up (D-Up)"),
        (9, "Use Power (D-Down)"),
        (10, "Previous Power (D-Left)"),
        (11, "Next Power (D-Right)"),
    ];

    /// Action-first Kid Icarus menu & screen keyboard bindings `(index_in_all_mut, label)`.
    pub const KIU_MENU_ACTIONS: [(usize, &'static str); 7] = [
        (22, "Toggle Bottom Screen"),
        (28, "Toggle Match Team Bars"),
        (0, "Confirm / Special (A)"),
        (1, "Cancel (B)"),
        (2, "Menu / Dodge (X)"),
        (6, "Pause (Start)"),
        (7, "Select"),
    ];

    /// Vehicle actions, listed with the Ground bindings (vehicles are part of land battles).
    pub const KIU_VEHICLE_ACTIONS: [(usize, &'static str); 2] =
        [(29, "Exit Vehicle"), (30, "Vehicle Special (Dash / Jump / Shield)")];

    /// The movement & combat actions Air Battles use, each with its own Flight binding
    /// (`Settings::flight_keys`). Everything else in flight keeps the Ground binding.
    pub const KIU_FLIGHT_ACTIONS: [(usize, &'static str); 12] = [
        (12, "Fly Up (Circle Up)"),
        (13, "Fly Down (Circle Down)"),
        (14, "Fly Left (Circle Left)"),
        (15, "Fly Right (Circle Right)"),
        (23, "Barrel Roll"),
        (4, "Fire / Attack (L)"),
        (16, "Fire / Attack Alt (ZL)"),
        (3, "Center Reticle (Y)"),
        (8, "Alt Fire / D-Pad Up (D-Up)"),
        (9, "Use Power (D-Down)"),
        (10, "Previous Power (D-Left)"),
        (11, "Next Power (D-Right)"),
    ];

    /// Ground-only actions (Z-target, cameras, zoom, vehicles, Land Tap Dodge). In flight they keep their
    /// Ground binding unless a Flight action was given that input (a Flight binding that
    /// differs from its Ground one), so a key moved for flying never also fires a Ground action.
    const GROUND_ONLY: [usize; 8] = [5, 24, 25, 26, 27, 29, 30, 31];

    /// The bindings in effect during Air Battles: these Ground bindings with the Flight
    /// actions taken from `flight`.
    pub fn for_flight(&self, flight: &Keys) -> Keys {
        let mut live = self.clone();
        let flight_all = flight.all();
        let mut flight_binds = Vec::new();
        {
            let slots = live.all_mut();
            for &(idx, _) in &Self::KIU_FLIGHT_ACTIONS {
                if *slots[idx].1 != flight_all[idx] {
                    flight_binds.push(flight_all[idx]);
                }
                *slots[idx].1 = flight_all[idx];
            }
            for idx in Self::GROUND_ONLY {
                let bind = *slots[idx].1;
                if bind != KeyBind::Unbound && flight_binds.contains(&bind) {
                    *slots[idx].1 = KeyBind::Unbound;
                }
            }
        }
        live
    }

    /// Extra 3DS buttons (ZR and New 3DS C-stick) kept in a secondary section.
    pub const KIU_EXTRA_ACTIONS: [(usize, &'static str); 5] = [
        (17, "Fire / Attack Alt (ZR)"),
        (18, "C-Stick Up"),
        (19, "C-Stick Down"),
        (20, "C-Stick Left"),
        (21, "C-Stick Right"),
    ];
}

/// Glyph / button-name style shown in the Controller settings UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ButtonLabels {
    /// Detect from the connected controller's name (falls back to Generic).
    #[default]
    Auto,
    Xbox,
    PlayStation,
    Nintendo,
    Generic,
}

/// Visibility mode for the on-screen multi-touch battle overlay (Android).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TouchOverlayMode {
    /// Show during KIU battles automatically when no physical controller is active.
    #[default]
    Auto,
    /// Always show during KIU battles even when a controller is connected.
    AlwaysOn,
    /// Hide the virtual touch overlay.
    Off,
}

impl TouchOverlayMode {
    pub fn label(self) -> &'static str {
        match self {
            TouchOverlayMode::Auto => "Auto (Hide with Controller)",
            TouchOverlayMode::AlwaysOn => "Always On",
            TouchOverlayMode::Off => "Off",
        }
    }
}

impl ButtonLabels {
    pub const ALL: [ButtonLabels; 5] = [
        ButtonLabels::Auto,
        ButtonLabels::Xbox,
        ButtonLabels::PlayStation,
        ButtonLabels::Nintendo,
        ButtonLabels::Generic,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ButtonLabels::Auto => "Auto (detect controller)",
            ButtonLabels::Xbox => "Xbox / Steam Deck",
            ButtonLabels::PlayStation => "PlayStation",
            ButtonLabels::Nintendo => "Nintendo Switch",
            ButtonLabels::Generic => "Generic / Positional",
        }
    }
}

/// In-game button prompt icon style drawn via dynamic 3DS shared-font glyphs
/// (and any Dolphin-style `dynamic_input_textures/` mod pack).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ButtonPromptStyle {
    /// Automatically switch between Keyboard & Mouse and the active controller
    /// (Xbox / PlayStation / Nintendo) based on the last used input device.
    #[default]
    Auto,
    /// Always show Keyboard & Mouse keycaps & mouse icons matching live bindings.
    KeyboardMouse,
    /// Always show Xbox / Steam Deck button prompts matching live bindings.
    Xbox,
    /// Always show PlayStation DualSense / DualShock prompts matching live bindings.
    PlayStation,
    /// Always show Nintendo Switch / Joy-Con prompts matching live bindings.
    Nintendo,
    /// Keep original Nintendo 3DS system font button icons untouched.
    Original3ds,
}

impl ButtonPromptStyle {
    pub const ALL: [ButtonPromptStyle; 6] = [
        ButtonPromptStyle::Auto,
        ButtonPromptStyle::KeyboardMouse,
        ButtonPromptStyle::Xbox,
        ButtonPromptStyle::PlayStation,
        ButtonPromptStyle::Nintendo,
        ButtonPromptStyle::Original3ds,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ButtonPromptStyle::Auto => "Auto (last active input)",
            ButtonPromptStyle::KeyboardMouse => "Keyboard & Mouse",
            ButtonPromptStyle::Xbox => "Xbox / Steam Deck",
            ButtonPromptStyle::PlayStation => "PlayStation",
            ButtonPromptStyle::Nintendo => "Nintendo",
            ButtonPromptStyle::Original3ds => "Original 3DS",
        }
    }
}

/// the controller buttons the console's buttons are on, the face buttons
/// where the 3DS has them rather than by their letters. the circle pad is
/// the left stick and the C-stick the right one. `Button::Unknown` means unbound.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PadButtons {
    pub a: Button,
    pub b: Button,
    pub x: Button,
    pub y: Button,
    pub l: Button,
    pub r: Button,
    pub start: Button,
    pub select: Button,
    pub up: Button,
    pub down: Button,
    pub left: Button,
    pub right: Button,
    pub zl: Button,
    pub zr: Button,
    /// Dedicated on-foot Sprint / Dodge button when `sprint_mode` is Hold or Toggle (default L3).
    pub sprint: Button,
    /// Optional button held on foot to pan/tilt the camera freely without centering or moving the reticle (default Unbound).
    pub free_camera: Button,
    /// Optional button to smoothly slide Together live-match team healthbar strips off/on screen (default D-Pad Up).
    pub toggle_team_bars: Button,
    /// Leave a vehicle by tapping its Dismount touch button (default: the B button's, South).
    pub exit_vehicle: Button,
    /// A vehicle's special action (dash, jump / hover, shield) by tapping its touch
    /// button (default: the A button's, East).
    pub vehicle_special: Button,
    /// Dedicated behind-Pit camera level & center, no lock-on (default L3). Configs saved
    /// before it was bindable load with L3, which was the fixed button for it.
    pub center_camera: Button,
    /// Dedicated Tap Dodge button for Land Battles (dash/dodge flick) and Air Battles
    /// (barrel roll), default South (Xbox A / Switch B / DualSense Cross).
    pub dodge: Button,
    /// Optional on-foot Land Battle camera zoom-in button (5% closer per press, default Unbound).
    pub camera_zoom_in: Button,
    /// Optional on-foot Land Battle camera zoom-out button (5% farther per press, default Unbound).
    pub camera_zoom_out: Button,
    /// Optional single-button on-foot Land Battle camera distance cycle (`100% -> 135% -> 170%`, default Unbound).
    pub camera_zoom_cycle: Button,
}

impl Default for PadButtons {
    fn default() -> Self {
        PadButtons {
            a: Button::East,
            b: Button::South,
            x: Button::North,
            y: Button::West,
            l: Button::LeftTrigger,
            r: Button::RightTrigger,
            start: Button::Start,
            select: Button::Select,
            up: Button::DPadUp,
            down: Button::DPadDown,
            left: Button::DPadLeft,
            right: Button::DPadRight,
            zl: Button::LeftTrigger2,
            zr: Button::RightTrigger2,
            sprint: Button::LeftThumb,
            free_camera: Button::Unknown,
            toggle_team_bars: Button::DPadUp,
            exit_vehicle: Button::South,
            vehicle_special: Button::East,
            center_camera: Button::LeftThumb,
            dodge: Button::South,
            camera_zoom_in: Button::Unknown,
            camera_zoom_out: Button::Unknown,
            camera_zoom_cycle: Button::Unknown,
        }
    }
}

impl PadButtons {
    /// Swaps right bumper and right trigger so RT/R2 Z-targets (R) and RB/R1 fires (ZR).
    pub fn swap_r_zr() -> Self {
        PadButtons {
            r: Button::RightTrigger2,
            zr: Button::RightTrigger,
            ..Self::default()
        }
    }

    /// Simple preset for controllers without secondary triggers (ZL/ZR left unbound).
    pub fn no_secondary_triggers() -> Self {
        PadButtons {
            zl: Button::Unknown,
            zr: Button::Unknown,
            ..Self::default()
        }
    }

    /// every binding with the name it goes by, to show and change them.
    pub fn all_mut(&mut self) -> [(&'static str, &mut Button); 24] {
        [
            ("A", &mut self.a),
            ("B", &mut self.b),
            ("X", &mut self.x),
            ("Y", &mut self.y),
            ("L", &mut self.l),
            ("R", &mut self.r),
            ("Start", &mut self.start),
            ("Select", &mut self.select),
            ("D-pad up", &mut self.up),
            ("D-pad down", &mut self.down),
            ("D-pad left", &mut self.left),
            ("D-pad right", &mut self.right),
            ("ZL", &mut self.zl),
            ("ZR", &mut self.zr),
            ("Sprint / Dodge", &mut self.sprint),
            ("Free camera pan", &mut self.free_camera),
            ("Toggle match team bars", &mut self.toggle_team_bars),
            ("Exit vehicle", &mut self.exit_vehicle),
            ("Vehicle special", &mut self.vehicle_special),
            ("Center camera", &mut self.center_camera),
            ("Tap dodge", &mut self.dodge),
            ("Camera zoom in", &mut self.camera_zoom_in),
            ("Camera zoom out", &mut self.camera_zoom_out),
            ("Cycle camera zoom", &mut self.camera_zoom_cycle),
        ]
    }

    /// Ground movement & combat actions `(index_in_all_mut, label, optional)` for the parchment UI.
    pub const KIU_GROUND_ACTIONS: [(usize, &'static str, bool); 17] = [
        (14, "Sprint / Dodge", true),
        (20, "Tap Dodge (Land)", true),
        (4, "Fire / Attack (L)", false),
        (12, "Fire / Attack Alt (ZL)", true),
        (13, "Fire / Attack Alt (ZR)", true),
        (5, "Z-Target / Recenter (R)", false),
        (15, "Free Camera Pan", true),
        (19, "Center Camera", true),
        (21, "Camera Zoom In (Land)", true),
        (22, "Camera Zoom Out (Land)", true),
        (23, "Cycle Camera Zoom (Land)", true),
        (3, "Recenter Reticle (Y)", false),
        (10, "Power Left (D-Left)", false),
        (11, "Power Right (D-Right)", false),
        (9, "Use Power (D-Down)", false),
        (8, "Alt Fire / D-Pad Up (D-Up)", false),
        (2, "Menu / Dodge (X)", false),
    ];

    /// Vehicle actions, listed with the Ground bindings.
    pub const KIU_VEHICLE_ACTIONS: [(usize, &'static str, bool); 2] =
        [(17, "Exit Vehicle", true), (18, "Vehicle Special (Dash / Jump / Shield)", true)];

    /// The actions Air Battles use, each with its own Flight binding (`Settings::flight_pad`).
    pub const KIU_FLIGHT_ACTIONS: [(usize, &'static str, bool); 9] = [
        (14, "Barrel Roll", true),
        (4, "Fire / Attack (L)", false),
        (12, "Fire / Attack Alt (ZL)", true),
        (13, "Fire / Attack Alt (ZR)", true),
        (3, "Recenter Reticle (Y)", false),
        (10, "Power Left (D-Left)", false),
        (11, "Power Right (D-Right)", false),
        (9, "Use Power (D-Down)", false),
        (8, "Alt Fire / D-Pad Up (D-Up)", false),
    ];

    /// Menu & screen actions, shared by both modes.
    pub const KIU_SHARED_ACTIONS: [(usize, &'static str, bool); 5] = [
        (0, "Confirm / Special (A)", false),
        (1, "Cancel (B)", false),
        (6, "Pause (Start)", false),
        (7, "Select", false),
        (16, "Toggle Match Team Bars", true),
    ];

    /// Ground-only actions (Z-target, free camera, Menu / Dodge, vehicles, center camera, Land Tap Dodge,
    /// Land camera zoom), see [`Keys::for_flight`]. In flight, Center Camera recenters the reticle on its Ground button.
    const GROUND_ONLY: [usize; 10] = [2, 5, 15, 17, 18, 19, 20, 21, 22, 23];

    /// The buttons in effect during Air Battles: these Ground buttons with the Flight
    /// actions taken from `flight`.
    pub fn for_flight(&self, flight: &PadButtons) -> PadButtons {
        let mut live = self.clone();
        let mut flight = flight.clone();
        let flight_all: Vec<Button> = flight.all_mut().into_iter().map(|(_, b)| *b).collect();
        let mut flight_buttons = Vec::new();
        {
            let slots = live.all_mut();
            for &(idx, _, _) in &Self::KIU_FLIGHT_ACTIONS {
                if *slots[idx].1 != flight_all[idx] {
                    flight_buttons.push(flight_all[idx]);
                }
                *slots[idx].1 = flight_all[idx];
            }
            for idx in Self::GROUND_ONLY {
                let button = *slots[idx].1;
                if button != Button::Unknown && flight_buttons.contains(&button) {
                    *slots[idx].1 = Button::Unknown;
                }
            }
        }
        live
    }

    /// each of the console's buttons and the controller button it is on.
    pub fn map(&self) -> [(PadState, Button); 14] {
        [
            (PadState::A, self.a),
            (PadState::B, self.b),
            (PadState::X, self.x),
            (PadState::Y, self.y),
            (PadState::L, self.l),
            (PadState::R, self.r),
            (PadState::START, self.start),
            (PadState::SELECT, self.select),
            (PadState::UP, self.up),
            (PadState::DOWN, self.down),
            (PadState::LEFT, self.left),
            (PadState::RIGHT, self.right),
            (PadState::ZL, self.zl),
            (PadState::ZR, self.zr),
        ]
    }

    /// The on-foot action that takes Center Camera's button from it, if any: a dedicated
    /// Sprint / Dodge, Free Camera Pan or fire on the same button wins, as the fixed L3 did.
    pub fn center_camera_taken_by(&self, dedicated_sprint: bool) -> Option<&'static str> {
        let center = self.center_camera;
        if center == Button::Unknown {
            None
        } else if dedicated_sprint && self.sprint == center {
            Some("Sprint / Dodge")
        } else if self.l == center || self.zl == center || self.zr == center {
            Some("Fire / Attack")
        } else if self.free_camera == center {
            Some("Free Camera Pan")
        } else {
            None
        }
    }

    /// Rebinds action `index` (matching [`Self::all_mut`]) to `button`.
    ///
    /// Preserves all other bindings so multiple actions (such as `Confirm (A)` and
    /// `Sprint / Dodge`) can intentionally share the same controller button.
    pub fn rebind(&mut self, index: usize, button: Button) {
        let mut all = self.all_mut();
        if let Some((_, slot)) = all.get_mut(index) {
            **slot = button;
        }
    }
}

/// Quick preset for Kid Icarus: Uprising's battle HUD & dialogue portraits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HudPreset {
    #[default]
    Full,
    Clean,
    Minimal,
    Off,
    Custom,
}

impl HudPreset {
    pub const ALL: [HudPreset; 5] = [
        HudPreset::Full,
        HudPreset::Clean,
        HudPreset::Minimal,
        HudPreset::Off,
        HudPreset::Custom,
    ];

    pub fn name(self) -> &'static str {
        match self {
            HudPreset::Full => "Full",
            HudPreset::Clean => "Clean",
            HudPreset::Minimal => "Minimal",
            HudPreset::Off => "Off",
            HudPreset::Custom => "Custom",
        }
    }
}

/// Corner anchor override for a movable battle HUD island on the 16:9 top screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HudCorner {
    #[default]
    Default,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Custom,
}

impl HudCorner {
    pub const ALL: [HudCorner; 6] = [
        HudCorner::Default,
        HudCorner::TopLeft,
        HudCorner::TopRight,
        HudCorner::BottomLeft,
        HudCorner::BottomRight,
        HudCorner::Custom,
    ];

    pub fn name(self) -> &'static str {
        match self {
            HudCorner::Default => "Default",
            HudCorner::TopLeft => "Top-Left",
            HudCorner::TopRight => "Top-Right",
            HudCorner::BottomLeft => "Bottom-Left",
            HudCorner::BottomRight => "Bottom-Right",
            HudCorner::Custom => "Custom",
        }
    }

    pub fn gpu_anchor(self) -> zakuro_gpu::HudAnchor {
        match self {
            HudCorner::Default => zakuro_gpu::HudAnchor::Default,
            HudCorner::TopLeft => zakuro_gpu::HudAnchor::TopLeft,
            HudCorner::TopRight => zakuro_gpu::HudAnchor::TopRight,
            HudCorner::BottomLeft => zakuro_gpu::HudAnchor::BottomLeft,
            HudCorner::BottomRight => zakuro_gpu::HudAnchor::BottomRight,
            HudCorner::Custom => zakuro_gpu::HudAnchor::Custom,
        }
    }
}

/// Which Kid Icarus: Uprising combat HUD profile is active in-game or selected in the HUD Designer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HudCombatMode {
    /// Land / ground combat (Power Selector Bar, Active Buff Icons, Item Pickup Cards, etc.).
    #[default]
    Ground,
    /// Air battle rail-shooter segments (3 Special Attack Orbs, Health, Score, Counters, Portraits).
    Air,
}

impl HudCombatMode {
    pub fn name(self) -> &'static str {
        match self {
            HudCombatMode::Ground => "Ground Combat",
            HudCombatMode::Air => "Air Combat",
        }
    }
}

/// Where the selected land-battle power's name is displayed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HudPowerLabel {
    #[default]
    Bottom,
    AboveBar,
    Off,
}

impl HudPowerLabel {
    pub const ALL: [HudPowerLabel; 3] = [
        HudPowerLabel::Bottom,
        HudPowerLabel::AboveBar,
        HudPowerLabel::Off,
    ];

    pub fn name(self) -> &'static str {
        match self {
            HudPowerLabel::Bottom => "Bottom",
            HudPowerLabel::AboveBar => "Above Bar",
            HudPowerLabel::Off => "Off",
        }
    }

    pub fn gpu_mode(self) -> zakuro_gpu::PowerLabelMode {
        match self {
            HudPowerLabel::Bottom => zakuro_gpu::PowerLabelMode::Bottom,
            HudPowerLabel::AboveBar => zakuro_gpu::PowerLabelMode::AboveBar,
            HudPowerLabel::Off => zakuro_gpu::PowerLabelMode::Off,
        }
    }
}

fn default_one() -> f32 {
    1.0
}

fn default_text_color() -> [u8; 3] {
    zakuro_gpu::hud::DEFAULT_TEXT_COLOR
}

fn default_counters_pos() -> [f32; 2] {
    HudSettings::DEFAULT_COUNTERS_POS
}

fn default_powers_pos() -> [f32; 2] {
    HudSettings::DEFAULT_POWERS_POS
}

fn default_buffs_pos() -> [f32; 2] {
    HudSettings::DEFAULT_BUFFS_POS
}

fn default_item_card_pos() -> [f32; 2] {
    HudSettings::DEFAULT_ITEM_CARD_POS
}

/// Independent Air Combat HUD layout & per-element sizing profile.
/// Automatically activated during Air Battle (`GAME_FLYING`) segments and edited via
/// the `Air Combat` mode in the HUD Designer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AirHudSettings {
    #[serde(deserialize_with = "or_default")]
    pub preset: HudPreset,
    pub show_portraits: bool,
    #[serde(default = "default_true")]
    pub show_subtitles: bool,
    pub show_counters: bool,
    pub show_powers: bool,
    pub show_item_cards: bool,
    pub item_card_condensed: bool,
    pub show_health: bool,
    pub show_score: bool,
    pub portrait_scale: f32,
    #[serde(default = "default_one")]
    pub subtitle_scale: f32,
    #[serde(default)]
    pub subtitle_offset: [f32; 2],
    #[serde(default = "default_text_color")]
    pub subtitle_color: [u8; 3],
    pub hud_scale: f32,
    pub hud_opacity: f32,
    #[serde(default = "default_one")]
    pub health_scale: f32,
    #[serde(default = "default_one")]
    pub score_scale: f32,
    #[serde(default = "default_one")]
    pub counters_scale: f32,
    #[serde(default = "default_one")]
    pub powers_scale: f32,
    #[serde(default = "default_one")]
    pub item_card_scale: f32,
    /// Per-element opacity, multiplied by `hud_opacity` like per-element scales are by
    /// `hud_scale`. Missing from older configs, where `1.0` keeps the old shared opacity.
    #[serde(default = "default_one")]
    pub counters_opacity: f32,
    /// Special Attack Orbs opacity (times `hud_opacity`).
    #[serde(default = "default_one")]
    pub powers_opacity: f32,
    #[serde(default = "default_one")]
    pub item_card_opacity: f32,
    #[serde(deserialize_with = "or_default")]
    pub counters_anchor: HudCorner,
    #[serde(deserialize_with = "or_default")]
    pub powers_anchor: HudCorner,
    #[serde(deserialize_with = "or_default")]
    pub item_card_anchor: HudCorner,
    #[serde(default = "default_counters_pos")]
    pub counters_pos: [f32; 2],
    #[serde(default = "default_powers_pos")]
    pub powers_pos: [f32; 2],
    #[serde(default = "default_item_card_pos")]
    pub item_card_pos: [f32; 2],
    /// The player's own Custom layout, kept while another preset is picked so choosing
    /// Custom again brings it back. `None` until Custom is first used.
    #[serde(deserialize_with = "or_default")]
    pub custom_layout: Option<AirHudCustomLayout>,
}

/// Everything a preset changes in the Air Combat profile, as saved for its Custom layout.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AirHudCustomLayout {
    pub show_portraits: bool,
    pub show_subtitles: bool,
    pub show_counters: bool,
    pub show_powers: bool,
    pub show_item_cards: bool,
    pub item_card_condensed: bool,
    pub show_health: bool,
    pub show_score: bool,
    pub portrait_scale: f32,
    pub subtitle_scale: f32,
    pub subtitle_offset: [f32; 2],
    #[serde(default = "default_text_color")]
    pub subtitle_color: [u8; 3],
    pub hud_scale: f32,
    pub hud_opacity: f32,
    pub health_scale: f32,
    pub score_scale: f32,
    pub counters_scale: f32,
    pub powers_scale: f32,
    pub item_card_scale: f32,
    pub counters_opacity: f32,
    pub powers_opacity: f32,
    pub item_card_opacity: f32,
    #[serde(deserialize_with = "or_default")]
    pub counters_anchor: HudCorner,
    #[serde(deserialize_with = "or_default")]
    pub powers_anchor: HudCorner,
    #[serde(deserialize_with = "or_default")]
    pub item_card_anchor: HudCorner,
    pub counters_pos: [f32; 2],
    pub powers_pos: [f32; 2],
    pub item_card_pos: [f32; 2],
}

impl Default for AirHudCustomLayout {
    fn default() -> Self {
        Self::capture(&AirHudSettings::default())
    }
}

impl AirHudCustomLayout {
    fn capture(air: &AirHudSettings) -> Self {
        // No `..`: a new profile field has to be added here (and so to the saved layout).
        let AirHudSettings {
            preset: _,
            show_portraits,
            show_subtitles,
            show_counters,
            show_powers,
            show_item_cards,
            item_card_condensed,
            show_health,
            show_score,
            portrait_scale,
            subtitle_scale,
            subtitle_offset,
            subtitle_color,
            hud_scale,
            hud_opacity,
            health_scale,
            score_scale,
            counters_scale,
            powers_scale,
            item_card_scale,
            counters_opacity,
            powers_opacity,
            item_card_opacity,
            counters_anchor,
            powers_anchor,
            item_card_anchor,
            counters_pos,
            powers_pos,
            item_card_pos,
            custom_layout: _,
        } = *air;
        Self {
            show_portraits,
            show_subtitles,
            show_counters,
            show_powers,
            show_item_cards,
            item_card_condensed,
            show_health,
            show_score,
            portrait_scale,
            subtitle_scale,
            subtitle_offset,
            subtitle_color,
            hud_scale,
            hud_opacity,
            health_scale,
            score_scale,
            counters_scale,
            powers_scale,
            item_card_scale,
            counters_opacity,
            powers_opacity,
            item_card_opacity,
            counters_anchor,
            powers_anchor,
            item_card_anchor,
            counters_pos,
            powers_pos,
            item_card_pos,
        }
    }

    /// Puts this layout back on `air`, on the Custom preset.
    fn restore(self, air: &mut AirHudSettings) {
        let Self {
            show_portraits,
            show_subtitles,
            show_counters,
            show_powers,
            show_item_cards,
            item_card_condensed,
            show_health,
            show_score,
            portrait_scale,
            subtitle_scale,
            subtitle_offset,
            subtitle_color,
            hud_scale,
            hud_opacity,
            health_scale,
            score_scale,
            counters_scale,
            powers_scale,
            item_card_scale,
            counters_opacity,
            powers_opacity,
            item_card_opacity,
            counters_anchor,
            powers_anchor,
            item_card_anchor,
            counters_pos,
            powers_pos,
            item_card_pos,
        } = self;
        *air = AirHudSettings {
            preset: HudPreset::Custom,
            show_portraits,
            show_subtitles,
            show_counters,
            show_powers,
            show_item_cards,
            item_card_condensed,
            show_health,
            show_score,
            portrait_scale,
            subtitle_scale,
            subtitle_offset,
            subtitle_color,
            hud_scale,
            hud_opacity,
            health_scale,
            score_scale,
            counters_scale,
            powers_scale,
            item_card_scale,
            counters_opacity,
            powers_opacity,
            item_card_opacity,
            counters_anchor,
            powers_anchor,
            item_card_anchor,
            counters_pos,
            powers_pos,
            item_card_pos,
            custom_layout: air.custom_layout,
        };
    }
}

impl Default for AirHudSettings {
    fn default() -> Self {
        Self {
            preset: HudPreset::Full,
            show_portraits: true,
            show_subtitles: true,
            show_counters: true,
            show_powers: true,
            show_item_cards: true,
            item_card_condensed: false,
            show_health: true,
            show_score: true,
            portrait_scale: 1.0,
            subtitle_scale: 1.0,
            subtitle_offset: zakuro_gpu::hud::DEFAULT_SUBTITLE_OFFSET,
            subtitle_color: zakuro_gpu::hud::DEFAULT_TEXT_COLOR,
            hud_scale: 1.0,
            hud_opacity: 1.0,
            health_scale: 1.0,
            score_scale: 1.0,
            counters_scale: 1.0,
            powers_scale: 1.0,
            item_card_scale: 1.0,
            counters_opacity: 1.0,
            powers_opacity: 1.0,
            item_card_opacity: 1.0,
            counters_anchor: HudCorner::Default,
            powers_anchor: HudCorner::Default,
            item_card_anchor: HudCorner::Default,
            counters_pos: HudSettings::DEFAULT_COUNTERS_POS,
            powers_pos: HudSettings::DEFAULT_POWERS_POS,
            item_card_pos: HudSettings::DEFAULT_ITEM_CARD_POS,
            custom_layout: None,
        }
    }
}

impl AirHudSettings {
    /// While on Custom, saves the current values as the Custom layout.
    fn remember_custom(&mut self) {
        if self.preset == HudPreset::Custom {
            self.custom_layout = Some(AirHudCustomLayout::capture(self));
        }
    }

    /// Re-detects the preset after an edit; a layout that is now Custom becomes the saved one.
    pub fn sync_preset(&mut self) {
        self.preset = self.detect_preset();
        self.remember_custom();
    }

    /// Applies a preset. Leaving Custom keeps its layout; choosing Custom from another preset
    /// brings that layout back (or keeps the current values when none was saved yet).
    pub fn apply_preset(&mut self, preset: HudPreset) {
        if preset == HudPreset::Custom {
            if self.preset != HudPreset::Custom {
                if let Some(layout) = self.custom_layout {
                    layout.restore(self);
                }
            }
            self.preset = HudPreset::Custom;
            self.remember_custom();
            return;
        }
        self.remember_custom();
        let custom_layout = self.custom_layout.take();
        match preset {
            HudPreset::Full => {
                *self = Self::default();
            }
            HudPreset::Clean => {
                *self = Self {
                    preset: HudPreset::Clean,
                    show_portraits: true,
                    show_subtitles: true,
                    show_counters: false,
                    show_powers: true,
                    show_item_cards: false,
                    item_card_condensed: false,
                    show_health: true,
                    show_score: true,
                    portrait_scale: 1.0,
                    hud_scale: 1.0,
                    hud_opacity: 0.90,
                    ..Self::default()
                };
            }
            HudPreset::Minimal => {
                *self = Self {
                    preset: HudPreset::Minimal,
                    show_portraits: false,
                    show_subtitles: true,
                    show_counters: false,
                    show_powers: true,
                    show_item_cards: false,
                    item_card_condensed: false,
                    show_health: true,
                    show_score: false,
                    portrait_scale: 1.0,
                    hud_scale: 0.85,
                    hud_opacity: 0.85,
                    ..Self::default()
                };
            }
            HudPreset::Off => {
                *self = Self {
                    preset: HudPreset::Off,
                    show_portraits: false,
                    show_subtitles: false,
                    show_counters: false,
                    show_powers: false,
                    show_item_cards: false,
                    item_card_condensed: false,
                    show_health: false,
                    show_score: false,
                    ..Self::default()
                };
            }
            HudPreset::Custom => {} // handled above
        }
        self.custom_layout = custom_layout;
    }

    pub fn detect_preset(&self) -> HudPreset {
        let approx = |a: f32, b: f32| (a - b).abs() < 0.005;
        let any_custom_anchor = matches!(self.counters_anchor, HudCorner::Custom)
            || matches!(self.powers_anchor, HudCorner::Custom)
            || matches!(self.item_card_anchor, HudCorner::Custom);
        if any_custom_anchor {
            return HudPreset::Custom;
        }
        let default_anchors = self.counters_anchor == HudCorner::Default
            && self.powers_anchor == HudCorner::Default
            && self.item_card_anchor == HudCorner::Default;
        let default_subtitles = approx(self.subtitle_scale, 1.0)
            && approx(self.subtitle_offset[0], 0.0)
            && approx(self.subtitle_offset[1], 0.0)
            && self.subtitle_color == zakuro_gpu::hud::DEFAULT_TEXT_COLOR;
        let default_elem_scales = approx(self.health_scale, 1.0)
            && approx(self.score_scale, 1.0)
            && approx(self.counters_scale, 1.0)
            && approx(self.powers_scale, 1.0)
            && approx(self.item_card_scale, 1.0)
            && approx(self.counters_opacity, 1.0)
            && approx(self.powers_opacity, 1.0)
            && approx(self.item_card_opacity, 1.0)
            && default_subtitles;

        if !self.show_portraits
            && !self.show_subtitles
            && !self.show_counters
            && !self.show_powers
            && !self.show_item_cards
            && !self.show_health
            && !self.show_score
        {
            return HudPreset::Off;
        }

        if self.show_portraits
            && self.show_subtitles
            && self.show_counters
            && self.show_powers
            && self.show_item_cards
            && !self.item_card_condensed
            && self.show_health
            && self.show_score
            && approx(self.portrait_scale, 1.0)
            && approx(self.hud_scale, 1.0)
            && approx(self.hud_opacity, 1.0)
            && default_elem_scales
            && default_anchors
        {
            return HudPreset::Full;
        }

        if self.show_portraits
            && self.show_subtitles
            && !self.show_counters
            && self.show_powers
            && !self.show_item_cards
            && !self.item_card_condensed
            && self.show_health
            && self.show_score
            && approx(self.portrait_scale, 1.0)
            && approx(self.hud_scale, 1.0)
            && approx(self.hud_opacity, 0.90)
            && default_elem_scales
            && default_anchors
        {
            return HudPreset::Clean;
        }

        if !self.show_portraits
            && self.show_subtitles
            && !self.show_counters
            && self.show_powers
            && !self.show_item_cards
            && !self.item_card_condensed
            && self.show_health
            && !self.show_score
            && approx(self.portrait_scale, 1.0)
            && approx(self.hud_scale, 0.85)
            && approx(self.hud_opacity, 0.85)
            && default_elem_scales
            && default_anchors
        {
            return HudPreset::Minimal;
        }

        HudPreset::Custom
    }
}

/// Kid Icarus: Uprising battle HUD & dialogue portrait customization settings.
/// Top-level fields represent the **Ground Combat** profile (100% backward-compatible with
/// v0.3.3 `settings.toml`), while [`HudSettings::air`] holds the independent **Air Combat** profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HudSettings {
    #[serde(deserialize_with = "or_default")]
    pub preset: HudPreset,
    pub show_portraits: bool,
    #[serde(default = "default_true")]
    pub show_subtitles: bool,
    pub show_counters: bool,
    pub show_powers: bool,
    pub show_buffs: bool,
    pub show_item_cards: bool,
    #[serde(default)]
    pub item_card_condensed: bool,
    pub show_health: bool,
    pub show_score: bool,
    #[serde(deserialize_with = "or_default")]
    pub power_label: HudPowerLabel,
    pub portrait_scale: f32,
    #[serde(default = "default_one")]
    pub subtitle_scale: f32,
    #[serde(default)]
    pub subtitle_offset: [f32; 2],
    #[serde(default = "default_text_color")]
    pub subtitle_color: [u8; 3],
    #[serde(default)]
    pub power_label_offset: [f32; 2],
    #[serde(default = "default_text_color")]
    pub power_label_color: [u8; 3],
    pub hud_scale: f32,
    pub hud_opacity: f32,
    #[serde(default = "default_one")]
    pub health_scale: f32,
    #[serde(default = "default_one")]
    pub score_scale: f32,
    #[serde(default = "default_one")]
    pub counters_scale: f32,
    #[serde(default = "default_one")]
    pub powers_scale: f32,
    #[serde(default = "default_one")]
    pub buffs_scale: f32,
    #[serde(default = "default_one")]
    pub item_card_scale: f32,
    /// Per-element opacity of the mirrored islands, multiplied by `hud_opacity` like
    /// per-element scales are by `hud_scale`. Missing from older configs, where `1.0`
    /// keeps every island at the old shared `hud_opacity`.
    #[serde(default = "default_one")]
    pub counters_opacity: f32,
    #[serde(default = "default_one")]
    pub powers_opacity: f32,
    #[serde(default = "default_one")]
    pub buffs_opacity: f32,
    #[serde(default = "default_one")]
    pub item_card_opacity: f32,
    #[serde(deserialize_with = "or_default")]
    pub counters_anchor: HudCorner,
    #[serde(deserialize_with = "or_default")]
    pub powers_anchor: HudCorner,
    #[serde(deserialize_with = "or_default")]
    pub buffs_anchor: HudCorner,
    #[serde(deserialize_with = "or_default")]
    pub item_card_anchor: HudCorner,
    /// Custom top-screen coordinates (in `400×240` space) when the corresponding anchor is [`HudCorner::Custom`].
    #[serde(default = "default_counters_pos")]
    pub counters_pos: [f32; 2],
    #[serde(default = "default_powers_pos")]
    pub powers_pos: [f32; 2],
    #[serde(default = "default_buffs_pos")]
    pub buffs_pos: [f32; 2],
    #[serde(default = "default_item_card_pos")]
    pub item_card_pos: [f32; 2],
    /// Independent Air Combat HUD profile (automatically active during Air Battle / `GAME_FLYING`).
    #[serde(default)]
    pub air: AirHudSettings,
    /// The player's own Ground Combat Custom layout, kept while another preset is picked so
    /// choosing Custom again brings it back. `None` until Custom is first used.
    #[serde(deserialize_with = "or_default")]
    pub custom_layout: Option<HudCustomLayout>,
}

/// Everything a preset changes in the Ground Combat profile, as saved for its Custom layout.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HudCustomLayout {
    pub show_portraits: bool,
    pub show_subtitles: bool,
    pub show_counters: bool,
    pub show_powers: bool,
    pub show_buffs: bool,
    pub show_item_cards: bool,
    pub item_card_condensed: bool,
    pub show_health: bool,
    pub show_score: bool,
    #[serde(deserialize_with = "or_default")]
    pub power_label: HudPowerLabel,
    pub portrait_scale: f32,
    pub subtitle_scale: f32,
    pub subtitle_offset: [f32; 2],
    #[serde(default = "default_text_color")]
    pub subtitle_color: [u8; 3],
    pub power_label_offset: [f32; 2],
    #[serde(default = "default_text_color")]
    pub power_label_color: [u8; 3],
    pub hud_scale: f32,
    pub hud_opacity: f32,
    pub health_scale: f32,
    pub score_scale: f32,
    pub counters_scale: f32,
    pub powers_scale: f32,
    pub buffs_scale: f32,
    pub item_card_scale: f32,
    pub counters_opacity: f32,
    pub powers_opacity: f32,
    pub buffs_opacity: f32,
    pub item_card_opacity: f32,
    #[serde(deserialize_with = "or_default")]
    pub counters_anchor: HudCorner,
    #[serde(deserialize_with = "or_default")]
    pub powers_anchor: HudCorner,
    #[serde(deserialize_with = "or_default")]
    pub buffs_anchor: HudCorner,
    #[serde(deserialize_with = "or_default")]
    pub item_card_anchor: HudCorner,
    pub counters_pos: [f32; 2],
    pub powers_pos: [f32; 2],
    pub buffs_pos: [f32; 2],
    pub item_card_pos: [f32; 2],
}

impl Default for HudCustomLayout {
    fn default() -> Self {
        Self::capture(&HudSettings::default())
    }
}

impl HudCustomLayout {
    fn capture(hud: &HudSettings) -> Self {
        // No `..`: a new profile field has to be added here (and so to the saved layout).
        let HudSettings {
            preset: _,
            show_portraits,
            show_subtitles,
            show_counters,
            show_powers,
            show_buffs,
            show_item_cards,
            item_card_condensed,
            show_health,
            show_score,
            power_label,
            portrait_scale,
            subtitle_scale,
            subtitle_offset,
            subtitle_color,
            power_label_offset,
            power_label_color,
            hud_scale,
            hud_opacity,
            health_scale,
            score_scale,
            counters_scale,
            powers_scale,
            buffs_scale,
            item_card_scale,
            counters_opacity,
            powers_opacity,
            buffs_opacity,
            item_card_opacity,
            counters_anchor,
            powers_anchor,
            buffs_anchor,
            item_card_anchor,
            counters_pos,
            powers_pos,
            buffs_pos,
            item_card_pos,
            air: _,
            custom_layout: _,
        } = *hud;
        Self {
            show_portraits,
            show_subtitles,
            show_counters,
            show_powers,
            show_buffs,
            show_item_cards,
            item_card_condensed,
            show_health,
            show_score,
            power_label,
            portrait_scale,
            subtitle_scale,
            subtitle_offset,
            subtitle_color,
            power_label_offset,
            power_label_color,
            hud_scale,
            hud_opacity,
            health_scale,
            score_scale,
            counters_scale,
            powers_scale,
            buffs_scale,
            item_card_scale,
            counters_opacity,
            powers_opacity,
            buffs_opacity,
            item_card_opacity,
            counters_anchor,
            powers_anchor,
            buffs_anchor,
            item_card_anchor,
            counters_pos,
            powers_pos,
            buffs_pos,
            item_card_pos,
        }
    }

    /// Puts this layout back on the Ground profile of `hud`, on the Custom preset.
    fn restore(self, hud: &mut HudSettings) {
        let Self {
            show_portraits,
            show_subtitles,
            show_counters,
            show_powers,
            show_buffs,
            show_item_cards,
            item_card_condensed,
            show_health,
            show_score,
            power_label,
            portrait_scale,
            subtitle_scale,
            subtitle_offset,
            subtitle_color,
            power_label_offset,
            power_label_color,
            hud_scale,
            hud_opacity,
            health_scale,
            score_scale,
            counters_scale,
            powers_scale,
            buffs_scale,
            item_card_scale,
            counters_opacity,
            powers_opacity,
            buffs_opacity,
            item_card_opacity,
            counters_anchor,
            powers_anchor,
            buffs_anchor,
            item_card_anchor,
            counters_pos,
            powers_pos,
            buffs_pos,
            item_card_pos,
        } = self;
        *hud = HudSettings {
            preset: HudPreset::Custom,
            show_portraits,
            show_subtitles,
            show_counters,
            show_powers,
            show_buffs,
            show_item_cards,
            item_card_condensed,
            show_health,
            show_score,
            power_label,
            portrait_scale,
            subtitle_scale,
            subtitle_offset,
            subtitle_color,
            power_label_offset,
            power_label_color,
            hud_scale,
            hud_opacity,
            health_scale,
            score_scale,
            counters_scale,
            powers_scale,
            buffs_scale,
            item_card_scale,
            counters_opacity,
            powers_opacity,
            buffs_opacity,
            item_card_opacity,
            counters_anchor,
            powers_anchor,
            buffs_anchor,
            item_card_anchor,
            counters_pos,
            powers_pos,
            buffs_pos,
            item_card_pos,
            air: std::mem::take(&mut hud.air),
            custom_layout: hud.custom_layout,
        };
    }
}

impl Default for HudSettings {
    fn default() -> Self {
        HudSettings {
            preset: HudPreset::Full,
            show_portraits: true,
            show_subtitles: true,
            show_counters: true,
            show_powers: true,
            show_buffs: true,
            show_item_cards: true,
            item_card_condensed: false,
            show_health: true,
            show_score: true,
            power_label: HudPowerLabel::Bottom,
            portrait_scale: 1.0,
            subtitle_scale: 1.0,
            subtitle_offset: zakuro_gpu::hud::DEFAULT_SUBTITLE_OFFSET,
            subtitle_color: zakuro_gpu::hud::DEFAULT_TEXT_COLOR,
            power_label_offset: zakuro_gpu::hud::DEFAULT_POWER_LABEL_OFFSET,
            power_label_color: zakuro_gpu::hud::DEFAULT_TEXT_COLOR,
            hud_scale: 1.0,
            hud_opacity: 1.0,
            health_scale: 1.0,
            score_scale: 1.0,
            counters_scale: 1.0,
            powers_scale: 1.0,
            buffs_scale: 1.0,
            item_card_scale: 1.0,
            counters_opacity: 1.0,
            powers_opacity: 1.0,
            buffs_opacity: 1.0,
            item_card_opacity: 1.0,
            counters_anchor: HudCorner::Default,
            powers_anchor: HudCorner::Default,
            buffs_anchor: HudCorner::Default,
            item_card_anchor: HudCorner::Default,
            counters_pos: Self::DEFAULT_COUNTERS_POS,
            powers_pos: Self::DEFAULT_POWERS_POS,
            buffs_pos: Self::DEFAULT_BUFFS_POS,
            item_card_pos: Self::DEFAULT_ITEM_CARD_POS,
            air: AirHudSettings::default(),
            custom_layout: None,
        }
    }
}

impl HudSettings {
    pub const PORTRAIT_SCALE_MIN: f32 = zakuro_gpu::hud::PORTRAIT_SCALE_MIN;
    pub const PORTRAIT_SCALE_MAX: f32 = zakuro_gpu::hud::PORTRAIT_SCALE_MAX;
    pub const SUBTITLE_SCALE_MIN: f32 = zakuro_gpu::hud::SUBTITLE_SCALE_MIN;
    pub const SUBTITLE_SCALE_MAX: f32 = zakuro_gpu::hud::SUBTITLE_SCALE_MAX;
    pub const SUBTITLE_OFFSET_X_MIN: f32 = zakuro_gpu::hud::SUBTITLE_OFFSET_X_MIN;
    pub const SUBTITLE_OFFSET_X_MAX: f32 = zakuro_gpu::hud::SUBTITLE_OFFSET_X_MAX;
    pub const SUBTITLE_OFFSET_Y_MIN: f32 = zakuro_gpu::hud::SUBTITLE_OFFSET_Y_MIN;
    pub const SUBTITLE_OFFSET_Y_MAX: f32 = zakuro_gpu::hud::SUBTITLE_OFFSET_Y_MAX;
    pub const POWER_LABEL_OFFSET_X_MIN: f32 = zakuro_gpu::hud::POWER_LABEL_OFFSET_X_MIN;
    pub const POWER_LABEL_OFFSET_X_MAX: f32 = zakuro_gpu::hud::POWER_LABEL_OFFSET_X_MAX;
    pub const POWER_LABEL_OFFSET_Y_MIN: f32 = zakuro_gpu::hud::POWER_LABEL_OFFSET_Y_MIN;
    pub const POWER_LABEL_OFFSET_Y_MAX: f32 = zakuro_gpu::hud::POWER_LABEL_OFFSET_Y_MAX;
    pub const ELEMENT_SCALE_MIN: f32 = zakuro_gpu::hud::ELEMENT_SCALE_MIN;
    pub const ELEMENT_SCALE_MAX: f32 = zakuro_gpu::hud::ELEMENT_SCALE_MAX;
    pub const HUD_SCALE_MIN: f32 = zakuro_gpu::hud::HUD_SCALE_MIN;
    pub const HUD_SCALE_MAX: f32 = zakuro_gpu::hud::HUD_SCALE_MAX;
    pub const HUD_OPACITY_MIN: f32 = zakuro_gpu::hud::HUD_OPACITY_MIN;
    pub const HUD_OPACITY_MAX: f32 = zakuro_gpu::hud::HUD_OPACITY_MAX;
    pub const ELEMENT_OPACITY_MIN: f32 = zakuro_gpu::hud::ELEMENT_OPACITY_MIN;
    pub const ELEMENT_OPACITY_MAX: f32 = zakuro_gpu::hud::ELEMENT_OPACITY_MAX;

    pub const DEFAULT_COUNTERS_POS: [f32; 2] = zakuro_gpu::hud::DEFAULT_COUNTERS_POS;
    pub const DEFAULT_POWERS_POS: [f32; 2] = zakuro_gpu::hud::DEFAULT_POWERS_POS;
    pub const DEFAULT_BUFFS_POS: [f32; 2] = zakuro_gpu::hud::DEFAULT_BUFFS_POS;
    pub const DEFAULT_ITEM_CARD_POS: [f32; 2] = zakuro_gpu::hud::DEFAULT_ITEM_CARD_POS;
    pub const DEFAULT_ITEM_CARD_CONDENSED_POS: [f32; 2] = zakuro_gpu::hud::DEFAULT_ITEM_CARD_CONDENSED_POS;

    /// Converts either the Ground Combat or Air Combat HUD profile into a live
    /// [`zakuro_gpu::HudConfig`] for the rasterizer.
    pub fn to_gpu_config(&self, mode: HudCombatMode) -> zakuro_gpu::HudConfig {
        match mode {
            HudCombatMode::Ground => zakuro_gpu::HudConfig {
                show_portraits: self.show_portraits,
                show_subtitles: self.show_subtitles,
                show_counters: self.show_counters,
                show_powers: self.show_powers,
                show_buffs: self.show_buffs,
                show_item_cards: self.show_item_cards,
                item_card_condensed: self.item_card_condensed,
                show_health: self.show_health,
                show_score: self.show_score,
                air_mode: false,
                power_label: self.power_label.gpu_mode(),
                portrait_scale: self.portrait_scale,
                subtitle_scale: self.subtitle_scale,
                subtitle_offset: self.subtitle_offset,
                subtitle_color: self.subtitle_color,
                power_label_offset: self.power_label_offset,
                power_label_color: self.power_label_color,
                hud_scale: self.hud_scale,
                hud_opacity: self.hud_opacity,
                health_scale: self.health_scale,
                score_scale: self.score_scale,
                counters_scale: self.counters_scale,
                powers_scale: self.powers_scale,
                buffs_scale: self.buffs_scale,
                item_card_scale: self.item_card_scale,
                counters_opacity: self.counters_opacity,
                powers_opacity: self.powers_opacity,
                buffs_opacity: self.buffs_opacity,
                item_card_opacity: self.item_card_opacity,
                counters_anchor: self.counters_anchor.gpu_anchor(),
                powers_anchor: self.powers_anchor.gpu_anchor(),
                buffs_anchor: self.buffs_anchor.gpu_anchor(),
                item_card_anchor: self.item_card_anchor.gpu_anchor(),
                counters_pos: self.counters_pos,
                powers_pos: self.powers_pos,
                buffs_pos: self.buffs_pos,
                item_card_pos: self.item_card_pos,
            },
            HudCombatMode::Air => zakuro_gpu::HudConfig {
                show_portraits: self.air.show_portraits,
                show_subtitles: self.air.show_subtitles,
                show_counters: self.air.show_counters,
                show_powers: self.air.show_powers,
                show_buffs: false,
                show_item_cards: self.air.show_item_cards,
                item_card_condensed: self.air.item_card_condensed,
                show_health: self.air.show_health,
                show_score: self.air.show_score,
                air_mode: true,
                power_label: zakuro_gpu::PowerLabelMode::Off,
                portrait_scale: self.air.portrait_scale,
                subtitle_scale: self.air.subtitle_scale,
                subtitle_offset: self.air.subtitle_offset,
                subtitle_color: self.air.subtitle_color,
                power_label_offset: zakuro_gpu::hud::DEFAULT_POWER_LABEL_OFFSET,
                power_label_color: self.power_label_color,
                hud_scale: self.air.hud_scale,
                hud_opacity: self.air.hud_opacity,
                health_scale: self.air.health_scale,
                score_scale: self.air.score_scale,
                counters_scale: self.air.counters_scale,
                powers_scale: self.air.powers_scale,
                buffs_scale: 1.0,
                item_card_scale: self.air.item_card_scale,
                counters_opacity: self.air.counters_opacity,
                powers_opacity: self.air.powers_opacity,
                buffs_opacity: 1.0,
                item_card_opacity: self.air.item_card_opacity,
                counters_anchor: self.air.counters_anchor.gpu_anchor(),
                powers_anchor: self.air.powers_anchor.gpu_anchor(),
                buffs_anchor: zakuro_gpu::HudAnchor::Default,
                item_card_anchor: self.air.item_card_anchor.gpu_anchor(),
                counters_pos: self.air.counters_pos,
                powers_pos: self.air.powers_pos,
                buffs_pos: Self::DEFAULT_BUFFS_POS,
                item_card_pos: self.air.item_card_pos,
            },
        }
    }

    /// Copies shared HUD layout, visibility, scales, opacity, and anchors between
    /// the Ground Combat and Air Combat profiles.
    pub fn copy_profile(&mut self, from: HudCombatMode, to: HudCombatMode) {
        if from == to {
            return;
        }
        match (from, to) {
            (HudCombatMode::Ground, HudCombatMode::Air) => {
                self.air.show_portraits = self.show_portraits;
                self.air.show_subtitles = self.show_subtitles;
                self.air.show_counters = self.show_counters;
                self.air.show_powers = self.show_powers;
                self.air.show_item_cards = self.show_item_cards;
                self.air.item_card_condensed = self.item_card_condensed;
                self.air.show_health = self.show_health;
                self.air.show_score = self.show_score;
                self.air.portrait_scale = self.portrait_scale;
                self.air.subtitle_scale = self.subtitle_scale;
                self.air.subtitle_offset = self.subtitle_offset;
                self.air.subtitle_color = self.subtitle_color;
                self.air.hud_scale = self.hud_scale;
                self.air.hud_opacity = self.hud_opacity;
                self.air.health_scale = self.health_scale;
                self.air.score_scale = self.score_scale;
                self.air.counters_scale = self.counters_scale;
                self.air.powers_scale = self.powers_scale;
                self.air.item_card_scale = self.item_card_scale;
                self.air.counters_opacity = self.counters_opacity;
                self.air.powers_opacity = self.powers_opacity;
                self.air.item_card_opacity = self.item_card_opacity;
                self.air.counters_anchor = self.counters_anchor;
                self.air.powers_anchor = self.powers_anchor;
                self.air.item_card_anchor = self.item_card_anchor;
                self.air.counters_pos = self.counters_pos;
                self.air.powers_pos = self.powers_pos;
                self.air.item_card_pos = self.item_card_pos;
                self.air.sync_preset();
            }
            (HudCombatMode::Air, HudCombatMode::Ground) => {
                self.show_portraits = self.air.show_portraits;
                self.show_subtitles = self.air.show_subtitles;
                self.show_counters = self.air.show_counters;
                self.show_powers = self.air.show_powers;
                self.show_item_cards = self.air.show_item_cards;
                self.item_card_condensed = self.air.item_card_condensed;
                self.show_health = self.air.show_health;
                self.show_score = self.air.show_score;
                self.portrait_scale = self.air.portrait_scale;
                self.subtitle_scale = self.air.subtitle_scale;
                self.subtitle_offset = self.air.subtitle_offset;
                self.subtitle_color = self.air.subtitle_color;
                self.hud_scale = self.air.hud_scale;
                self.hud_opacity = self.air.hud_opacity;
                self.health_scale = self.air.health_scale;
                self.score_scale = self.air.score_scale;
                self.counters_scale = self.air.counters_scale;
                self.powers_scale = self.air.powers_scale;
                self.item_card_scale = self.air.item_card_scale;
                self.counters_opacity = self.air.counters_opacity;
                self.powers_opacity = self.air.powers_opacity;
                self.item_card_opacity = self.air.item_card_opacity;
                self.counters_anchor = self.air.counters_anchor;
                self.powers_anchor = self.air.powers_anchor;
                self.item_card_anchor = self.air.item_card_anchor;
                self.counters_pos = self.air.counters_pos;
                self.powers_pos = self.air.powers_pos;
                self.item_card_pos = self.air.item_card_pos;
                self.sync_preset();
            }
            _ => {}
        }
    }

    /// Resets only the specified combat mode's HUD profile back to canonical defaults (the
    /// Full preset). Its saved Custom layout is kept, so choosing Custom brings it back.
    pub fn reset_profile(&mut self, mode: HudCombatMode) {
        self.apply_preset_for(mode, HudPreset::Full);
    }

    pub fn preset_for(&self, mode: HudCombatMode) -> HudPreset {
        match mode {
            HudCombatMode::Ground => self.preset,
            HudCombatMode::Air => self.air.preset,
        }
    }

    pub fn apply_preset_for(&mut self, mode: HudCombatMode, preset: HudPreset) {
        match mode {
            HudCombatMode::Ground => self.apply_preset(preset),
            HudCombatMode::Air => self.air.apply_preset(preset),
        }
    }

    /// Re-detects a profile's preset after an edit; a layout that is now Custom becomes that
    /// profile's saved Custom layout.
    pub fn sync_preset_for(&mut self, mode: HudCombatMode) {
        match mode {
            HudCombatMode::Ground => self.sync_preset(),
            HudCombatMode::Air => self.air.sync_preset(),
        }
    }

    /// Ground Combat half of [`Self::sync_preset_for`].
    pub fn sync_preset(&mut self) {
        self.preset = self.detect_preset();
        self.remember_custom();
    }

    /// While the Ground profile is on Custom, saves its current values as the Custom layout.
    fn remember_custom(&mut self) {
        if self.preset == HudPreset::Custom {
            self.custom_layout = Some(HudCustomLayout::capture(self));
        }
    }

    /// The profiles whose saved Custom layout an edit from `before` to `self` replaced while
    /// they were on a built-in preset (the edits to ask about first).
    pub fn replaced_custom_layouts(&self, before: &HudSettings) -> Vec<HudCombatMode> {
        let ground = before.preset != HudPreset::Custom
            && before.custom_layout.is_some()
            && self.custom_layout != before.custom_layout;
        let air = before.air.preset != HudPreset::Custom
            && before.air.custom_layout.is_some()
            && self.air.custom_layout != before.air.custom_layout;
        [(HudCombatMode::Ground, ground), (HudCombatMode::Air, air)]
            .into_iter()
            .filter_map(|(mode, replaced)| replaced.then_some(mode))
            .collect()
    }

    /// Gives a profile on Custom with no saved layout (a config from before layouts were
    /// saved) its current values as the saved layout.
    fn seed_custom_layouts(&mut self) {
        if self.custom_layout.is_none() {
            self.remember_custom();
        }
        if self.air.custom_layout.is_none() {
            self.air.remember_custom();
        }
    }

    /// Applies a named HUD preset to the Ground Combat profile (preserving the Air profile),
    /// resetting toggles, scales, opacity, corner anchors, and custom drag positions to that
    /// preset's canonical values. Leaving Custom keeps its layout; selecting `Custom` from
    /// another preset brings that layout back, or keeps the current values when none was saved.
    pub fn apply_preset(&mut self, preset: HudPreset) {
        if preset == HudPreset::Custom {
            if self.preset != HudPreset::Custom {
                if let Some(layout) = self.custom_layout {
                    layout.restore(self);
                }
            }
            self.preset = HudPreset::Custom;
            self.remember_custom();
            return;
        }
        self.remember_custom();
        let custom_layout = self.custom_layout.take();
        let air = self.air.clone();
        match preset {
            HudPreset::Full => {
                *self = HudSettings { air, ..HudSettings::default() };
            }
            HudPreset::Clean => {
                *self = HudSettings {
                    preset: HudPreset::Clean,
                    show_portraits: true,
                    show_subtitles: true,
                    show_counters: false,
                    show_powers: true,
                    show_buffs: false,
                    show_item_cards: false,
                    show_health: true,
                    show_score: true,
                    power_label: HudPowerLabel::Bottom,
                    portrait_scale: 1.0,
                    hud_scale: 1.0,
                    hud_opacity: 0.90,
                    air,
                    ..HudSettings::default()
                };
            }
            HudPreset::Minimal => {
                *self = HudSettings {
                    preset: HudPreset::Minimal,
                    show_portraits: false,
                    show_subtitles: true,
                    show_counters: false,
                    show_powers: true,
                    show_buffs: false,
                    show_item_cards: false,
                    show_health: true,
                    show_score: false,
                    power_label: HudPowerLabel::Off,
                    portrait_scale: 1.0,
                    hud_scale: 0.85,
                    hud_opacity: 0.85,
                    air,
                    ..HudSettings::default()
                };
            }
            HudPreset::Off => {
                *self = HudSettings {
                    preset: HudPreset::Off,
                    show_portraits: false,
                    show_subtitles: false,
                    show_counters: false,
                    show_powers: false,
                    show_buffs: false,
                    show_item_cards: false,
                    show_health: false,
                    show_score: false,
                    power_label: HudPowerLabel::Off,
                    air,
                    ..HudSettings::default()
                };
            }
            HudPreset::Custom => {} // handled above
        }
        self.custom_layout = custom_layout;
    }

    /// Detects whether the current Ground Combat toggles, scales, opacity, and anchors match a
    /// built-in preset, returning `HudPreset::Custom` otherwise (including whenever any element
    /// uses [`HudCorner::Custom`] or a non-100% per-element scale or opacity).
    pub fn detect_preset(&self) -> HudPreset {
        let approx = |a: f32, b: f32| (a - b).abs() < 0.005;
        let any_custom_anchor = matches!(self.counters_anchor, HudCorner::Custom)
            || matches!(self.powers_anchor, HudCorner::Custom)
            || matches!(self.buffs_anchor, HudCorner::Custom)
            || matches!(self.item_card_anchor, HudCorner::Custom);
        if any_custom_anchor {
            return HudPreset::Custom;
        }
        let default_anchors = self.counters_anchor == HudCorner::Default
            && self.powers_anchor == HudCorner::Default
            && self.buffs_anchor == HudCorner::Default
            && self.item_card_anchor == HudCorner::Default;
        let default_subtitles = approx(self.subtitle_scale, 1.0)
            && approx(self.subtitle_offset[0], 0.0)
            && approx(self.subtitle_offset[1], 0.0)
            && self.subtitle_color == zakuro_gpu::hud::DEFAULT_TEXT_COLOR
            && approx(self.power_label_offset[0], 0.0)
            && approx(self.power_label_offset[1], 0.0)
            && self.power_label_color == zakuro_gpu::hud::DEFAULT_TEXT_COLOR;
        let default_elem_scales = approx(self.health_scale, 1.0)
            && approx(self.score_scale, 1.0)
            && approx(self.counters_scale, 1.0)
            && approx(self.powers_scale, 1.0)
            && approx(self.buffs_scale, 1.0)
            && approx(self.item_card_scale, 1.0)
            && approx(self.counters_opacity, 1.0)
            && approx(self.powers_opacity, 1.0)
            && approx(self.buffs_opacity, 1.0)
            && approx(self.item_card_opacity, 1.0)
            && default_subtitles;

        if !self.show_portraits
            && !self.show_subtitles
            && !self.show_counters
            && !self.show_powers
            && !self.show_buffs
            && !self.show_item_cards
            && !self.show_health
            && !self.show_score
            && self.power_label == HudPowerLabel::Off
        {
            return HudPreset::Off;
        }

        if self.show_portraits
            && self.show_subtitles
            && self.show_counters
            && self.show_powers
            && self.show_buffs
            && self.show_item_cards
            && !self.item_card_condensed
            && self.show_health
            && self.show_score
            && self.power_label == HudPowerLabel::Bottom
            && approx(self.portrait_scale, 1.0)
            && approx(self.hud_scale, 1.0)
            && approx(self.hud_opacity, 1.0)
            && default_elem_scales
            && default_anchors
        {
            return HudPreset::Full;
        }

        if self.show_portraits
            && self.show_subtitles
            && !self.show_counters
            && self.show_powers
            && !self.show_buffs
            && !self.show_item_cards
            && !self.item_card_condensed
            && self.show_health
            && self.show_score
            && self.power_label == HudPowerLabel::Bottom
            && approx(self.portrait_scale, 1.0)
            && approx(self.hud_scale, 1.0)
            && approx(self.hud_opacity, 0.90)
            && default_elem_scales
            && default_anchors
        {
            return HudPreset::Clean;
        }

        if !self.show_portraits
            && self.show_subtitles
            && !self.show_counters
            && self.show_powers
            && !self.show_buffs
            && !self.show_item_cards
            && !self.item_card_condensed
            && self.show_health
            && !self.show_score
            && self.power_label == HudPowerLabel::Off
            && approx(self.portrait_scale, 1.0)
            && approx(self.hud_scale, 0.85)
            && approx(self.hud_opacity, 0.85)
            && default_elem_scales
            && default_anchors
        {
            return HudPreset::Minimal;
        }

        HudPreset::Custom
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// the folder the library lists games from.
    pub games: Option<PathBuf>,
    /// the Kid Icarus: Uprising (USA) ROM path saved for KIU-first PC mode.
    #[serde(default)]
    pub rom_path: Option<PathBuf>,
    /// the console's system language, which titles pick their localised
    /// text and files by.
    #[serde(deserialize_with = "or_default")]
    pub language: Language,
    #[serde(deserialize_with = "or_default")]
    pub renderer: Renderer,
    /// While a backend change is unconfirmed: the backend to go back to. Set when the
    /// backend is changed in the settings, cleared once the new one is kept.
    #[serde(default, deserialize_with = "or_default")]
    pub renderer_trial: Option<Renderer>,
    /// launches begun with the unconfirmed backend; one that never got confirmed (a crash,
    /// a hang, a black screen closed) makes the next launch go back.
    pub renderer_trial_launches: u8,
    /// draw the 3D on the GPU rather than in software.
    pub hardware_rasterizer: bool,
    /// how many times the console's resolution the GPU draws the 3D at.
    pub resolution: u32,
    /// anisotropic texture filtering level for mipmapped 3D surfaces (`1` = off, up to `16`).
    pub anisotropy: u32,
    /// 3D-only real-time lighting, GTAO, soft HDR bloom, tone mapping, atmosphere, and Dynamic DoF.
    #[serde(default)]
    pub post_fx: zakuro_gpu::PostFxConfig,
    /// wait for display vertical sync (FIFO / Mailbox) or unlock immediately.
    pub vsync: bool,
    /// target display frame rate cap (30, 60, 90, 120, 144, 165, 240, or Uncapped).
    #[serde(deserialize_with = "or_default")]
    pub fps_limit: FpsLimit,
    /// draw the texture packs put in games' mods folders.
    pub texture_packs: bool,
    /// save each texture the game reads as a PNG under dump/textures, named
    /// for texture packs, to start one from.
    pub dump_textures: bool,
    /// run Kid Icarus: Uprising's gameplay simulation natively at 60 Hz (with
    /// automatic 30 FPS fallback in Together Mode and 30 FPS cutscenes/movies).
    #[serde(default)]
    pub native_60fps: bool,
    /// draw a picture in between each two of a game at 30 frames a second.
    pub frame_interpolation: bool,
    /// run a game's recompiled code when it has some, rather than
    /// interpreting everything.
    pub recompiled: bool,
    /// window size, times the console's.
    pub scale: u32,
    /// presentation window mode (Windowed, Windowed Borderless, or Fullscreen).
    #[serde(deserialize_with = "or_default")]
    pub window_mode: WindowMode,
    /// legacy fullscreen flag kept in sync for backwards compatibility with older configs.
    pub fullscreen: bool,
    /// Linux: Wayland or X11 (XWayland) for the window, from the next launch.
    #[serde(deserialize_with = "or_default")]
    pub window_system: WindowSystem,
    /// whether first-launch KIU hardware/layout defaults have already been applied.
    pub kiu_defaults_applied: bool,
    #[serde(deserialize_with = "or_default")]
    pub layout: Screens,
    /// how the screens' pixels look scaled up.
    #[serde(deserialize_with = "or_default")]
    pub filter: Filter,
    /// scale the screens by whole numbers only, leaving a border.
    pub integer_scale: bool,
    /// how wide the top screen shows.
    #[serde(deserialize_with = "or_default")]
    pub top_shape: TopShape,
    /// Battle HUD scale factor (`0.50..=1.50`).
    #[serde(default = "default_unit_scale")]
    pub hud_scale: f32,
    /// Battle reticle scale factor (`0.50..=1.50`).
    #[serde(default = "default_unit_scale")]
    pub reticle_scale: f32,
    /// One-time migration flag so existing v0.2.x installs upgrade from 5:3 to 16:9 Widescreen
    /// default while preserving any subsequent manual choice of 5:3.
    #[serde(default)]
    pub widescreen_default_migrated: bool,
    /// how the 3D shows.
    #[serde(deserialize_with = "or_default")]
    pub stereo: Stereo3d,
    /// how deep games draw the 3D, the console's slider, 0 to 100.
    pub depth_3d: u32,
    /// each eye gets the other's picture.
    pub swap_eyes: bool,
    /// 0 to 1.
    pub volume: f32,
    /// Spoken character voice lines volume multiplier (0.0 = muted, 1.0 = default, up to 2.0 = 200%).
    #[serde(default = "default_voice_volume")]
    pub voice_volume: f32,
    pub mute: bool,
    /// Play ROM-extracted Kid Icarus: Uprising click & scrollbar SFX in pause/settings menus.
    #[serde(default = "default_true")]
    pub menu_sfx: bool,
    /// Spoken voice language (requires an imported Japanese Voice Pack for `Japanese`).
    #[serde(default, deserialize_with = "or_default")]
    pub voice_language: VoiceLanguage,
    pub show_fps: bool,
    /// the keyboard controls, drawn where the window has no screen.
    pub show_controls: bool,
    /// bottom screen pixels mouse aim moves the stylus for a pixel of the
    /// mouse's, flying and on foot.
    pub air_aim_speed: f32,
    pub land_aim_speed: f32,
    /// Apply gentle low-speed easing (mouse acceleration) to mouse aim deltas.
    /// Off by default for 1:1 raw linear mouse aim in both Air and Land battles.
    #[serde(default)]
    pub mouse_acceleration: bool,
    /// Legacy combined mouse invert flags (migrated into Air/Land fields on load).
    #[serde(default, skip_serializing)]
    pub invert_aim_x: bool,
    #[serde(default, skip_serializing)]
    pub invert_aim_y: bool,
    /// Invert horizontal / vertical mouse aim in Air battles.
    #[serde(default)]
    pub invert_air_aim_x: bool,
    #[serde(default)]
    pub invert_air_aim_y: bool,
    /// Invert horizontal / vertical mouse aim in Land battles (and vehicles).
    #[serde(default)]
    pub invert_land_aim_x: bool,
    #[serde(default)]
    pub invert_land_aim_y: bool,
    /// Expand ground-battle vertical look limits by +10 deg each way (`-25..+22` deg).
    #[serde(default = "default_true")]
    pub expand_land_pitch: bool,
    /// On-foot camera boom distance multiplier (`0.75..=1.75`, `1.0` default = vanilla KIU).
    #[serde(default = "default_unit_scale")]
    pub land_camera_distance: f32,
    /// Additive on-foot vertical FOV offset in degrees (`-10..=30`, `0` default = vanilla KIU).
    #[serde(default)]
    pub land_fov_offset: f32,
    /// Additive Air Battle / Orbit vertical FOV offset in degrees (`-10..=30`, `0` default = vanilla KIU).
    #[serde(default)]
    pub air_fov_offset: f32,
    /// When enabled, scrolling the mouse wheel directly zooms the Land Battle camera in/out.
    #[serde(default)]
    pub scroll_wheel_zoom: bool,
    /// When enabled, hovering the mouse cursor over native KIU menu buttons/dialogs highlights them automatically.
    #[serde(default)]
    pub menu_mouse_hover: bool,
    /// On-foot camera pan mode for Mouse / Keyboard (Always-On Direct Camera by default,
    /// or Box Aim + Hold/Toggle Free Camera Pan).
    #[serde(default = "default_land_camera_mode", deserialize_with = "or_default_land_camera_mode")]
    pub land_camera_mode: CameraPanMode,
    /// the game stops while another window has the focus.
    pub pause_unfocused: bool,
    /// mouse aim comes back as it was when the window gets the focus back.
    pub recapture_mouse: bool,
    /// show what the game is doing on the player's Discord profile.
    pub discord_presence: bool,
    /// Controls when in-app top-right parchment achievement popups appear.
    #[serde(default, deserialize_with = "or_default")]
    pub achievement_popups: AchievementPopupMode,
    /// a picture behind the library.
    pub background: Option<PathBuf>,
    /// a font file for the shared font's stand-in (the game's text) to draw
    /// with in place of the one found on the system, None to search. the
    /// ZAKURO_FONT variable still comes first.
    #[serde(default)]
    pub font_path: Option<PathBuf>,
    /// how much of it shows, 0 to 1.
    pub background_opacity: f32,
    pub keys: Keys,
    pub pad: PadButtons,
    /// Air Battle bindings for the actions in [`Keys::KIU_FLIGHT_ACTIONS`]; the rest of
    /// this set is unused. Starts as a copy of `keys`.
    pub flight_keys: Keys,
    /// Air Battle buttons for the actions in [`PadButtons::KIU_FLIGHT_ACTIONS`]. Starts as a copy of `pad`.
    pub flight_pad: PadButtons,
    /// Keyboard & Mouse / Touch on-foot sprint / dodge mode: Classic, dedicated Hold button, or Toggle button.
    /// Defaults to `ToggleButton` on Android (one-tap Sprint/Walk toggle on touch controls) and `Classic` on desktop.
    #[serde(default = "default_sprint_mode", deserialize_with = "or_default_sprint_mode")]
    pub sprint_mode: SprintMode,
    /// Controller on-foot sprint / dodge mode (independent of Keyboard & Mouse): Classic, Hold, or Toggle.
    #[serde(default, deserialize_with = "or_default")]
    pub pad_sprint_mode: SprintMode,
    /// Manual Air Battle barrel roll: suppresses accidental Circle Pad flicks while flying and
    /// triggers a barrel roll in the held direction when pressing the Sprint / Dodge binding.
    #[serde(default)]
    pub air_manual_barrel_roll: bool,
    /// When enabled, Pit's close-range blue reposition dash (`StAround`) only triggers while
    /// actively locked onto a nearby enemy via Lock-On (`R` / `L3`), preventing accidental
    /// reposition dashes when sweeping the reticle across enemies (#50).
    #[serde(default)]
    pub reposition_dash_lock_on_only: bool,
    /// When enabled, keyboard WASD moves at walking pace (`0.5x` Circle Pad) on foot by default.
    /// Holding Shift (Classic) or using the Sprint binding (Dedicated) restores full speed (`1.0x`).
    #[serde(default)]
    pub walk_by_default: bool,
    /// Controller Right Stick on-foot camera pan mode (Hold/Toggle or Always-On Direct Camera).
    #[serde(default, deserialize_with = "or_default")]
    pub pad_stick_camera_mode: CameraPanMode,
    /// Controller Gyro on-foot camera pan mode (Hold/Toggle or Always-On Direct Camera).
    #[serde(default, deserialize_with = "or_default")]
    pub pad_gyro_camera_mode: CameraPanMode,
    /// The gyro points at the game's menus like a mouse: buttons highlight under it and the
    /// tap button presses them. Off by default.
    #[serde(default)]
    pub pad_gyro_menu_pointer: bool,
    /// Glyph / label style for controller button names.
    #[serde(deserialize_with = "or_default")]
    pub pad_labels: ButtonLabels,
    /// In-game dynamic button prompt icon style (shared font & dynamic_input_textures).
    #[serde(default, deserialize_with = "or_default")]
    pub button_prompts: ButtonPromptStyle,
    /// Gamepad right-stick aim speed multipliers (air and land).
    pub pad_air_speed: f32,
    pub pad_land_speed: f32,
    /// Gamepad stick deadzone (0.03..=0.30).
    pub pad_deadzone: f32,
    /// Legacy combined gamepad invert flags (migrated into Air/Land fields on load).
    #[serde(default, skip_serializing)]
    pub pad_invert_x: bool,
    #[serde(default, skip_serializing)]
    pub pad_invert_y: bool,
    /// Invert horizontal / vertical right-stick & gyro aiming in Air battles.
    #[serde(default)]
    pub pad_invert_air_x: bool,
    #[serde(default)]
    pub pad_invert_air_y: bool,
    /// Invert horizontal / vertical right-stick & gyro aiming in Land battles (and vehicles).
    #[serde(default)]
    pub pad_invert_land_x: bool,
    #[serde(default)]
    pub pad_invert_land_y: bool,
    /// Enable native HID gyro aiming on DualSense / DualShock 4 / Switch Pro / Steam Deck.
    pub pad_gyro: bool,
    /// Coordinate space for controller gyro aiming (`local` = controller-relative with roll blend,
    /// `global` = gravity-aligned world space).
    #[serde(default, deserialize_with = "or_default")]
    pub pad_gyro_space: GyroSpace,
    /// Gyro aim sensitivity multiplier (0.2..=3.0).
    pub pad_gyro_speed: f32,
    /// Enable Cemuhook / DSU UDP gyro client fallback (DS4Windows, BetterJoy, DualSenseX, SteamDeckGyroDSU).
    #[serde(default = "default_true")]
    pub dsu_gyro: bool,
    /// Host / IP address of the Cemuhook DSU UDP server (default `127.0.0.1`).
    #[serde(default = "default_dsu_host")]
    pub dsu_host: String,
    /// Port of the Cemuhook DSU UDP server (default `26760`, DS4Windows default).
    #[serde(default = "default_dsu_port")]
    pub dsu_port: u16,
    /// Prefer Cemuhook / DSU UDP gyro over native HID gyro when both are available (useful with DS4Windows).
    #[serde(default)]
    pub dsu_prefer: bool,
    /// Desktop SDL3 controller + gyro backend (default `true`; uncheck to use the legacy backend).
    #[serde(default = "default_true")]
    pub use_sdl_controller: bool,
    /// Enable the virtual 3DS local wireless switch so solo `Together -> Nearby` / LAN rooms work.
    #[serde(default = "default_true")]
    pub local_wireless: bool,
    /// the enhancements turned on, by name, for each game by its title id.
    /// Customizable Kid Icarus: Uprising battle HUD & dialogue portrait layout.
    #[serde(default)]
    pub hud: HudSettings,
    pub enhancements: std::collections::BTreeMap<String, Vec<String>>,
    /// what the console's cameras see, and the picture when it is one.
    #[serde(deserialize_with = "or_default")]
    pub camera: CameraSource,
    pub camera_picture: Option<PathBuf>,
    /// the name the player goes by in rooms, the console's own too.
    pub nickname: String,
    /// the number that tells this console apart over local wireless, made
    /// once.
    pub console_id: u64,
    /// the room last joined, and the one opened, its name and port.
    pub room_address: String,
    pub room_name: String,
    pub room_port: u16,
    /// Base URL for the IP-protected Cloudflare Durable Object public rooms server.
    #[serde(default = "default_public_room_server_url")]
    pub public_room_server_url: String,
    /// Whether Iroh Invite/Friends P2P rooms route strictly through relays to hide player IPs.
    #[serde(default = "default_true")]
    pub p2p_hide_ip: bool,
    /// Base or `/lobby` URL for the legacy Citra/Azahar public rooms directory.
    #[serde(default = "default_lobby_api_url")]
    pub lobby_api_url: String,
    /// Whether to filter the Public Rooms browser to Kid Icarus: Uprising lobbies.
    #[serde(default = "default_true")]
    pub lobby_kiu_only: bool,
    /// Last-used direct Azahar/Citra room address (`host:port`).
    #[serde(default)]
    pub citra_room_address: String,
    /// Online infrastructure mode for `ac:u` / `frd:u` (`Offline`, `Pretendo`, `Custom`).
    #[serde(default, deserialize_with = "or_default")]
    pub online_mode: zakuro_core::OnlineMode,
    /// check GitHub Releases automatically on startup (KIU desktop launcher).
    pub check_updates_on_startup: bool,
    /// include pre-release / snapshot test builds in the desktop auto-updater.
    pub update_prereleases: bool,
    /// Android multi-touch battle overlay visibility mode.
    #[serde(deserialize_with = "or_default")]
    pub touch_overlay: TouchOverlayMode,
    /// Whether dragging on the right aim zone also fires pit's weapon automatically.
    pub touch_fire_while_aiming: bool,
    /// Global touch overlay control scale multiplier (`0.65..=1.50`, default `1.0`).
    #[serde(default = "default_unit_scale")]
    pub touch_scale: f32,
    /// Global touch overlay opacity (`0.20..=1.00`, default `0.75`).
    #[serde(default = "default_touch_opacity")]
    pub touch_opacity: f32,
    /// Mirrors touch overlay stick/aim zones and left/right pills for left-handed play.
    #[serde(default)]
    pub touch_left_handed: bool,
    /// Replaces the Fire+Aim ring with a dedicated Fire pill + pure-aim drag zone (for tablet/claw play).
    #[serde(default)]
    pub touch_separate_fire: bool,
    /// Shows a dedicated on-foot Sprint / Dodge pill on the touch overlay.
    #[serde(default = "default_true")]
    pub touch_show_sprint_pill: bool,
    /// Shows an optional on-foot Free Camera toggle pill (`MOUSE_LOOK_FREE`) on the touch overlay.
    #[serde(default)]
    pub touch_show_free_cam_pill: bool,
    /// User-selected Android custom Vulkan driver `.so` path (e.g. extracted Turnip).
    pub android_custom_driver_path: Option<PathBuf>,
    /// Friendly name of the selected Android custom Vulkan driver.
    pub android_custom_driver_name: Option<String>,
    /// Android orientation preference (unlocks Portrait/Auto-rotate for Stacked layout).
    #[serde(default)]
    pub android_orientation: AndroidOrientation,
    /// Dual-screen Android handheld / external monitor routing (Bottom or Top on 2nd display).
    #[serde(default)]
    pub android_secondary_display: SecondaryDisplayMode,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            games: None,
            rom_path: None,
            language: Language::English,
            renderer: Renderer::Vulkan,
            renderer_trial: None,
            renderer_trial_launches: 0,
            hardware_rasterizer: true,
            resolution: 3,
            anisotropy: 16,
            post_fx: zakuro_gpu::PostFxConfig::nintendo_crisp(),
            vsync: true,
            fps_limit: FpsLimit::Fps60,
            texture_packs: true,
            dump_textures: false,
            native_60fps: false,
            frame_interpolation: !cfg!(target_os = "android"),
            recompiled: true,
            scale: 3,
            window_mode: WindowMode::Windowed,
            fullscreen: false,
            window_system: WindowSystem::Auto,
            kiu_defaults_applied: false,
            layout: Screens::Auto,
            filter: Filter::Smooth,
            integer_scale: false,
            top_shape: TopShape::Wide16x9,
            hud_scale: 1.0,
            reticle_scale: 1.0,
            widescreen_default_migrated: true,
            stereo: Stereo3d::Off,
            depth_3d: 50,
            swap_eyes: false,
            volume: 1.0,
            voice_volume: 1.0,
            mute: false,
            menu_sfx: true,
            voice_language: VoiceLanguage::English,
            show_fps: false,
            show_controls: false,
            air_aim_speed: 0.3,
            land_aim_speed: 0.3,
            mouse_acceleration: false,
            invert_aim_x: false,
            invert_aim_y: false,
            invert_air_aim_x: false,
            invert_air_aim_y: false,
            invert_land_aim_x: false,
            invert_land_aim_y: false,
            expand_land_pitch: true,
            land_camera_distance: 1.0,
            land_fov_offset: 0.0,
            air_fov_offset: 0.0,
            scroll_wheel_zoom: false,
            menu_mouse_hover: false,
            land_camera_mode: default_land_camera_mode(),
            pause_unfocused: true,
            recapture_mouse: true,
            discord_presence: false,
            achievement_popups: AchievementPopupMode::Auto,
            background: None,
            font_path: None,
            background_opacity: 0.35,
            keys: Keys::default(),
            pad: PadButtons::default(),
            flight_keys: Keys::default(),
            flight_pad: PadButtons::default(),
            sprint_mode: default_sprint_mode(),
            pad_sprint_mode: SprintMode::Classic,
            air_manual_barrel_roll: false,
            reposition_dash_lock_on_only: false,
            walk_by_default: false,
            pad_stick_camera_mode: CameraPanMode::Hold,
            pad_gyro_camera_mode: CameraPanMode::Hold,
            pad_gyro_menu_pointer: false,
            pad_labels: ButtonLabels::Auto,
            button_prompts: ButtonPromptStyle::Auto,
            pad_air_speed: 1.0,
            pad_land_speed: 1.0,
            pad_deadzone: 0.10,
            pad_invert_x: false,
            pad_invert_y: false,
            pad_invert_air_x: false,
            pad_invert_air_y: false,
            pad_invert_land_x: false,
            pad_invert_land_y: false,
            pad_gyro: true,
            pad_gyro_space: GyroSpace::Local,
            pad_gyro_speed: 1.0,
            dsu_prefer: false,
            use_sdl_controller: true,
            local_wireless: true,
            dsu_gyro: true,
            dsu_host: default_dsu_host(),
            dsu_port: default_dsu_port(),
            hud: HudSettings::default(),
            enhancements: std::collections::BTreeMap::new(),
            camera: CameraSource::Webcam,
            camera_picture: None,
            nickname: String::new(),
            console_id: 0,
            room_address: String::new(),
            room_name: String::new(),
            room_port: zakuro_core::room::DEFAULT_PORT,
            public_room_server_url: default_public_room_server_url(),
            p2p_hide_ip: true,
            lobby_api_url: default_lobby_api_url(),
            lobby_kiu_only: true,
            citra_room_address: String::new(),
            online_mode: zakuro_core::OnlineMode::Offline,
            check_updates_on_startup: false,
            update_prereleases: false,
            touch_overlay: TouchOverlayMode::Auto,
            touch_fire_while_aiming: true,
            touch_scale: default_unit_scale(),
            touch_opacity: default_touch_opacity(),
            touch_left_handed: false,
            touch_separate_fire: false,
            touch_show_sprint_pill: true,
            touch_show_free_cam_pill: false,
            android_custom_driver_path: None,
            android_custom_driver_name: None,
            android_orientation: AndroidOrientation::Auto,
            android_secondary_display: SecondaryDisplayMode::Off,
        }
    }
}

/// a setting's value, or its default when the file holds one this build
/// does not know, a newer Zakuro's say, so that one value does not lose all
/// the others.
fn default_unit_scale() -> f32 {
    1.0
}

fn default_touch_opacity() -> f32 {
    0.75
}

fn default_land_camera_mode() -> CameraPanMode {
    CameraPanMode::AlwaysOn
}

fn or_default_land_camera_mode<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<CameraPanMode, D::Error> {
    let value = toml::Value::deserialize(deserializer)?;
    Ok(CameraPanMode::deserialize(value).unwrap_or_else(|_| default_land_camera_mode()))
}

fn default_sprint_mode() -> SprintMode {
    if cfg!(target_os = "android") {
        SprintMode::ToggleButton
    } else {
        SprintMode::Classic
    }
}

fn or_default_sprint_mode<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<SprintMode, D::Error> {
    let value = toml::Value::deserialize(deserializer)?;
    Ok(SprintMode::deserialize(value).unwrap_or_else(|_| default_sprint_mode()))
}

fn default_dsu_host() -> String {
    "127.0.0.1".to_owned()
}

fn default_dsu_port() -> u16 {
    26760
}

fn default_voice_volume() -> f32 {
    1.0
}

fn default_true() -> bool {
    true
}

fn default_public_room_server_url() -> String {
    crate::ws_room::DEFAULT_PUBLIC_ROOM_URL.to_owned()
}

fn default_lobby_api_url() -> String {
    crate::lobby_directory::DEFAULT_LOBBY_URL.to_owned()
}

fn or_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    let value = toml::Value::deserialize(deserializer)?;
    Ok(T::deserialize(value).unwrap_or_default())
}

impl Settings {
    pub const TOUCH_SCALE_MIN: f32 = 0.65;
    pub const TOUCH_SCALE_MAX: f32 = 1.50;
    pub const TOUCH_OPACITY_MIN: f32 = 0.20;
    pub const TOUCH_OPACITY_MAX: f32 = 1.00;

    /// where the console's 3D slider is, down while the 3D is off, so games
    /// do not draw a picture nobody sees. Values above 100% (up to 300%) boost
    /// stereoscopic separation beyond the original 3DS maximum.
    pub fn slider_3d(&self) -> f32 {
        if self.stereo == Stereo3d::Off {
            0.0
        } else {
            self.depth_3d.min(300) as f32 / 100.0
        }
    }

    /// the 3D the presenter shows.
    pub fn stereo(&self) -> zakuro_gpu::Stereo {
        zakuro_gpu::Stereo { mode: self.stereo.mode(), swap: self.swap_eyes }
    }

    /// Parses saved settings TOML, migrating legacy `fullscreen = true` when
    /// `window_mode` was not yet written and legacy combined `invert_aim_*` / `pad_invert_*`
    /// flags into separate Air / Land invert fields.
    pub fn from_toml_str(text: &str) -> Result<Settings, toml::de::Error> {
        let parsed_val = toml::from_str::<toml::Value>(text).ok();
        let has_key = |k: &str| {
            parsed_val
                .as_ref()
                .and_then(|v| v.as_table().map(|t| t.contains_key(k)))
                .unwrap_or(false)
        };
        let has_nested = |table: &str, k: &str| {
            parsed_val
                .as_ref()
                .and_then(|v| v.get(table))
                .and_then(|t| t.as_table().map(|t| t.contains_key(k)))
                .unwrap_or(false)
        };
        let mut settings: Settings = toml::from_str(text)?;
        settings.migrate_bindings(
            has_key("keys") && !has_nested("keys", "exit_vehicle"),
            has_key("keys") && !has_nested("keys", "vehicle_special"),
            has_key("pad") && !has_nested("pad", "exit_vehicle"),
            has_key("pad") && !has_nested("pad", "vehicle_special"),
            !has_key("flight_keys"),
            !has_key("flight_pad"),
        );
        if !has_key("window_mode") && settings.fullscreen {
            settings.window_mode = WindowMode::Borderless;
        }
        settings.fullscreen = settings.window_mode.is_fullscreen_like();
        // One-time upgrade for existing v0.2.x configs where 5:3 Console was the only default:
        // switch to 16:9 Widescreen once, while respecting any explicit future choice of 5:3.
        if !has_key("widescreen_default_migrated") {
            if settings.top_shape == TopShape::Console {
                settings.top_shape = TopShape::Wide16x9;
            }
            settings.widescreen_default_migrated = true;
        }
        // Migrate legacy combined aim-inversion flags when separate Air/Land keys are absent.
        if settings.invert_aim_x && !has_key("invert_air_aim_x") && !has_key("invert_land_aim_x") {
            settings.invert_air_aim_x = true;
            settings.invert_land_aim_x = true;
        }
        if settings.invert_aim_y && !has_key("invert_air_aim_y") && !has_key("invert_land_aim_y") {
            settings.invert_air_aim_y = true;
            settings.invert_land_aim_y = true;
        }
        if settings.pad_invert_x && !has_key("pad_invert_air_x") && !has_key("pad_invert_land_x") {
            settings.pad_invert_air_x = true;
            settings.pad_invert_land_x = true;
        }
        if settings.pad_invert_y && !has_key("pad_invert_air_y") && !has_key("pad_invert_land_y") {
            settings.pad_invert_air_y = true;
            settings.pad_invert_land_y = true;
        }
        // Carry over v0.3.3 top-level `hud_scale` into `[hud]` on first upgrade.
        if !has_key("hud") && has_key("hud_scale") {
            settings.hud.hud_scale = settings
                .hud_scale
                .clamp(HudSettings::HUD_SCALE_MIN, HudSettings::HUD_SCALE_MAX);
        }
        settings.clamp_in_place();
        // Configs from before Custom layouts were saved: a profile on Custom keeps its values
        // and they become its saved layout.
        settings.hud.seed_custom_layouts();
        Ok(settings)
    }

    /// Clamps numeric settings (aim speeds, HUD scales/offsets, touch overlay) to valid finite
    /// ranges so hand-edited configs or imported presets can never leave out-of-range or NaN values.
    pub fn clamp_in_place(&mut self) {
        let clamp_f = |v: f32, min: f32, max: f32, fallback: f32| {
            if v.is_finite() { v.clamp(min, max) } else { fallback }
        };
        self.touch_scale = clamp_f(self.touch_scale, Self::TOUCH_SCALE_MIN, Self::TOUCH_SCALE_MAX, default_unit_scale());
        self.touch_opacity = clamp_f(self.touch_opacity, Self::TOUCH_OPACITY_MIN, Self::TOUCH_OPACITY_MAX, default_touch_opacity());
        self.reticle_scale = clamp_f(self.reticle_scale, kiu_common::RETICLE_SCALE_MIN, kiu_common::RETICLE_SCALE_MAX, default_unit_scale());
        self.land_camera_distance = clamp_f(
            self.land_camera_distance,
            kiu_common::LAND_CAMERA_DISTANCE_MIN,
            kiu_common::LAND_CAMERA_DISTANCE_MAX,
            default_unit_scale(),
        );
        self.land_fov_offset = clamp_f(
            self.land_fov_offset,
            kiu_common::LAND_FOV_OFFSET_MIN_DEG,
            kiu_common::LAND_FOV_OFFSET_MAX_DEG,
            0.0,
        );
        self.air_fov_offset = clamp_f(
            self.air_fov_offset,
            kiu_common::AIR_FOV_OFFSET_MIN_DEG,
            kiu_common::AIR_FOV_OFFSET_MAX_DEG,
            0.0,
        );
        self.post_fx.sanitize();
        self.post_fx.sync_preset_label();
        self.air_aim_speed = clamp_f(self.air_aim_speed, 0.05, 3.0, 0.3);
        self.land_aim_speed = clamp_f(self.land_aim_speed, 0.05, 3.0, 0.3);
        self.pad_air_speed = clamp_f(self.pad_air_speed, 0.2, 3.0, 1.0);
        self.pad_land_speed = clamp_f(self.pad_land_speed, 0.2, 3.0, 1.0);
        self.pad_deadzone = clamp_f(self.pad_deadzone, 0.03, 0.30, 0.10);
        self.pad_gyro_speed = clamp_f(self.pad_gyro_speed, 0.2, 3.0, 1.0);

        let clamp_hud_scale = |v: f32| clamp_f(v, HudSettings::HUD_SCALE_MIN, HudSettings::HUD_SCALE_MAX, 1.0);
        let clamp_hud_opacity = |v: f32| clamp_f(v, HudSettings::HUD_OPACITY_MIN, HudSettings::HUD_OPACITY_MAX, 1.0);
        let clamp_portrait_scale = |v: f32| clamp_f(v, HudSettings::PORTRAIT_SCALE_MIN, HudSettings::PORTRAIT_SCALE_MAX, 1.0);
        let clamp_subtitle_scale = |v: f32| clamp_f(v, HudSettings::SUBTITLE_SCALE_MIN, HudSettings::SUBTITLE_SCALE_MAX, 1.0);
        let clamp_elem_scale = |v: f32| clamp_f(v, HudSettings::ELEMENT_SCALE_MIN, HudSettings::ELEMENT_SCALE_MAX, 1.0);
        let clamp_elem_opacity = |v: f32| clamp_f(v, HudSettings::ELEMENT_OPACITY_MIN, HudSettings::ELEMENT_OPACITY_MAX, 1.0);

        self.hud.portrait_scale = clamp_portrait_scale(self.hud.portrait_scale);
        self.hud.subtitle_scale = clamp_subtitle_scale(self.hud.subtitle_scale);
        self.hud.subtitle_offset = zakuro_gpu::hud::clamp_subtitle_offset(self.hud.subtitle_offset);
        self.hud.power_label_offset = zakuro_gpu::hud::clamp_power_label_offset(self.hud.power_label_offset);
        self.hud.hud_scale = clamp_hud_scale(self.hud.hud_scale);
        self.hud.hud_opacity = clamp_hud_opacity(self.hud.hud_opacity);
        self.hud.health_scale = clamp_elem_scale(self.hud.health_scale);
        self.hud.score_scale = clamp_elem_scale(self.hud.score_scale);
        self.hud.counters_scale = clamp_elem_scale(self.hud.counters_scale);
        self.hud.powers_scale = clamp_elem_scale(self.hud.powers_scale);
        self.hud.buffs_scale = clamp_elem_scale(self.hud.buffs_scale);
        self.hud.item_card_scale = clamp_elem_scale(self.hud.item_card_scale);
        self.hud.counters_opacity = clamp_elem_opacity(self.hud.counters_opacity);
        self.hud.powers_opacity = clamp_elem_opacity(self.hud.powers_opacity);
        self.hud.buffs_opacity = clamp_elem_opacity(self.hud.buffs_opacity);
        self.hud.item_card_opacity = clamp_elem_opacity(self.hud.item_card_opacity);

        self.hud.air.portrait_scale = clamp_portrait_scale(self.hud.air.portrait_scale);
        self.hud.air.subtitle_scale = clamp_subtitle_scale(self.hud.air.subtitle_scale);
        self.hud.air.subtitle_offset = zakuro_gpu::hud::clamp_subtitle_offset(self.hud.air.subtitle_offset);
        self.hud.air.hud_scale = clamp_hud_scale(self.hud.air.hud_scale);
        self.hud.air.hud_opacity = clamp_hud_opacity(self.hud.air.hud_opacity);
        self.hud.air.health_scale = clamp_elem_scale(self.hud.air.health_scale);
        self.hud.air.score_scale = clamp_elem_scale(self.hud.air.score_scale);
        self.hud.air.counters_scale = clamp_elem_scale(self.hud.air.counters_scale);
        self.hud.air.powers_scale = clamp_elem_scale(self.hud.air.powers_scale);
        self.hud.air.item_card_scale = clamp_elem_scale(self.hud.air.item_card_scale);
        self.hud.air.counters_opacity = clamp_elem_opacity(self.hud.air.counters_opacity);
        self.hud.air.powers_opacity = clamp_elem_opacity(self.hud.air.powers_opacity);
        self.hud.air.item_card_opacity = clamp_elem_opacity(self.hud.air.item_card_opacity);

        if let Some(layout) = self.hud.custom_layout.as_mut() {
            layout.portrait_scale = clamp_portrait_scale(layout.portrait_scale);
            layout.subtitle_scale = clamp_subtitle_scale(layout.subtitle_scale);
            layout.subtitle_offset = zakuro_gpu::hud::clamp_subtitle_offset(layout.subtitle_offset);
            layout.power_label_offset = zakuro_gpu::hud::clamp_power_label_offset(layout.power_label_offset);
            layout.hud_scale = clamp_hud_scale(layout.hud_scale);
            layout.hud_opacity = clamp_hud_opacity(layout.hud_opacity);
            layout.health_scale = clamp_elem_scale(layout.health_scale);
            layout.score_scale = clamp_elem_scale(layout.score_scale);
            layout.counters_scale = clamp_elem_scale(layout.counters_scale);
            layout.powers_scale = clamp_elem_scale(layout.powers_scale);
            layout.buffs_scale = clamp_elem_scale(layout.buffs_scale);
            layout.item_card_scale = clamp_elem_scale(layout.item_card_scale);
            layout.counters_opacity = clamp_elem_opacity(layout.counters_opacity);
            layout.powers_opacity = clamp_elem_opacity(layout.powers_opacity);
            layout.buffs_opacity = clamp_elem_opacity(layout.buffs_opacity);
            layout.item_card_opacity = clamp_elem_opacity(layout.item_card_opacity);
        }
        if let Some(layout) = self.hud.air.custom_layout.as_mut() {
            layout.portrait_scale = clamp_portrait_scale(layout.portrait_scale);
            layout.subtitle_scale = clamp_subtitle_scale(layout.subtitle_scale);
            layout.subtitle_offset = zakuro_gpu::hud::clamp_subtitle_offset(layout.subtitle_offset);
            layout.hud_scale = clamp_hud_scale(layout.hud_scale);
            layout.hud_opacity = clamp_hud_opacity(layout.hud_opacity);
            layout.health_scale = clamp_elem_scale(layout.health_scale);
            layout.score_scale = clamp_elem_scale(layout.score_scale);
            layout.counters_scale = clamp_elem_scale(layout.counters_scale);
            layout.powers_scale = clamp_elem_scale(layout.powers_scale);
            layout.item_card_scale = clamp_elem_scale(layout.item_card_scale);
            layout.counters_opacity = clamp_elem_opacity(layout.counters_opacity);
            layout.powers_opacity = clamp_elem_opacity(layout.powers_opacity);
            layout.item_card_opacity = clamp_elem_opacity(layout.item_card_opacity);
        }
    }

    /// Brings bindings saved before vehicle actions and Flight bindings existed up to date
    /// without changing how anything plays:
    /// - controller Exit Vehicle / Vehicle Special start on the player's own B / A buttons,
    ///   which is what tapped those touch buttons before;
    /// - keyboard Exit Vehicle takes F and Vehicle Special Left Shift only when the player
    ///   has not put that key on another action (F on Use Power and Shift on Sprint / Dodge
    ///   are fine, they do not act in vehicles); otherwise they start on the player's B / A;
    /// - Flight bindings start as a copy of the player's Ground bindings.
    fn migrate_bindings(
        &mut self,
        keys_exit: bool,
        keys_special: bool,
        pad_exit: bool,
        pad_special: bool,
        flight_keys: bool,
        flight_pad: bool,
    ) {
        let taken = |keys: &Keys, bind: KeyBind, own: usize| {
            keys.all()[..29].iter().enumerate().any(|(i, &b)| i != own && b == bind)
        };
        if keys_exit {
            let f = KeyBind::Key(KeyCode::KeyF);
            self.keys.exit_vehicle = if taken(&self.keys, f, 9) { self.keys.b } else { f };
        }
        if keys_special {
            let shift = KeyBind::Key(KeyCode::ShiftLeft);
            self.keys.vehicle_special = if taken(&self.keys, shift, 23) { self.keys.a } else { shift };
        }
        if pad_exit {
            self.pad.exit_vehicle = self.pad.b;
        }
        if pad_special {
            self.pad.vehicle_special = self.pad.a;
        }
        if flight_keys {
            self.flight_keys = self.keys.clone();
        }
        if flight_pad {
            self.flight_pad = self.pad.clone();
        }
    }

    /// Records a backend chosen in the settings: the first change from a confirmed backend
    /// starts a trial; changing back to it before restarting cancels the trial.
    pub fn choose_renderer(&mut self, previous: Renderer) {
        match self.renderer_trial {
            Some(original) if original == self.renderer => self.confirm_renderer(),
            Some(_) => self.renderer_trial_launches = 0,
            None if previous != self.renderer => {
                self.renderer_trial = Some(previous);
                self.renderer_trial_launches = 0;
            }
            None => {}
        }
    }

    /// Called once at launch, before the backend starts (save right after, so a crash
    /// while starting still counts).
    pub fn begin_renderer_trial(&mut self) -> RendererTrial {
        match self.renderer_trial {
            None => RendererTrial::None,
            Some(back_to) if self.renderer_trial_launches == 0 => {
                self.renderer_trial_launches = 1;
                RendererTrial::Trying { back_to }
            }
            Some(_) => {
                let failed = self.renderer;
                self.revert_renderer();
                RendererTrial::WentBack { failed }
            }
        }
    }

    /// Keeps the backend on trial.
    pub fn confirm_renderer(&mut self) {
        self.renderer_trial = None;
        self.renderer_trial_launches = 0;
    }

    /// Goes back to the backend used before the trial.
    pub fn revert_renderer(&mut self) {
        if let Some(back_to) = self.renderer_trial.take() {
            self.renderer = back_to;
        }
        self.renderer_trial_launches = 0;
    }

    /// The keyboard bindings being edited: Flight's or Ground's.
    pub fn keys_for_mut(&mut self, flight: bool) -> &mut Keys {
        if flight { &mut self.flight_keys } else { &mut self.keys }
    }

    /// The controller buttons being edited: Flight's or Ground's.
    pub fn pad_for_mut(&mut self, flight: bool) -> &mut PadButtons {
        if flight { &mut self.flight_pad } else { &mut self.pad }
    }

    /// The keyboard bindings in effect, in an Air Battle or not.
    pub fn live_keys(&self, flying: bool) -> Keys {
        if flying { self.keys.for_flight(&self.flight_keys) } else { self.keys.clone() }
    }

    /// The controller buttons in effect, in an Air Battle or not.
    pub fn live_pad(&self, flying: bool) -> PadButtons {
        if flying { self.pad.for_flight(&self.flight_pad) } else { self.pad.clone() }
    }

    /// the saved settings, or the defaults when there are none.
    pub fn load() -> Settings {
        let Some(path) = active_path() else { return Settings::default() };
        Self::load_from(&path)
    }

    /// loads settings from an explicit `settings.toml` path, falling back to
    /// defaults if missing or unreadable.
    pub fn load_from(path: &Path) -> Settings {
        match std::fs::read_to_string(path) {
            Ok(text) => Settings::from_toml_str(&text).unwrap_or_else(|error| {
                // kept aside, the next save would write over it
                let aside = path.with_extension("toml.bad");
                let _ = std::fs::copy(path, &aside);
                log::warn!("could not read {}, {error}, using the defaults, it is kept as {}", path.display(), aside.display());
                Settings::default()
            }),
            Err(_) => Settings::default(),
        }
    }

    pub fn save(&self) {
        let Some(path) = active_path() else { return };
        if let Err(error) = self.save_to(&path) {
            log::warn!("could not save the settings to {}, {error}", path.display());
        }
    }

    /// writes settings to an explicit `settings.toml` path, creating parent
    /// directories as needed.
    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        let text = toml::to_string_pretty(self).map_err(|error| error.to_string())?;
        write(path, &text).map_err(|error| error.to_string())
    }
}

fn write(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, text)
}

static SETTINGS_PATH_OVERRIDE: std::sync::RwLock<Option<PathBuf>> = std::sync::RwLock::new(None);

/// Overrides the active `settings.toml` location used by `Settings::load()`,
/// `Settings::save()`, and `settings::exists()` (used by Portable / Local mode
/// and `--data <dir>`). Passing `None` restores the OS default path.
pub fn set_settings_path(path: Option<PathBuf>) {
    if let Ok(mut guard) = SETTINGS_PATH_OVERRIDE.write() {
        *guard = path;
    }
}

/// Active `settings.toml` path (explicit override if set, otherwise OS default).
pub fn active_path() -> Option<PathBuf> {
    if let Ok(guard) = SETTINGS_PATH_OVERRIDE.read() {
        if let Some(path) = guard.as_ref() {
            return Some(path.clone());
        }
    }
    crate::storage::default_settings_path()
}

/// whether a saved settings file already exists on disk.
pub fn exists() -> bool {
    active_path().is_some_and(|path| path.exists())
}

/// Top-level keys already present in the saved `settings.toml` (if any), so first-launch
/// hardware defaults never clobber settings pre-configured by RecompLauncher or the user.
pub fn existing_top_level_keys() -> std::collections::HashSet<String> {
    let Some(path) = active_path() else {
        return std::collections::HashSet::new();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return std::collections::HashSet::new();
    };
    toml::from_str::<toml::Value>(&text)
        .ok()
        .and_then(|v| v.as_table().map(|t| t.keys().cloned().collect()))
        .unwrap_or_default()
}

/// Which portable sections to include when exporting a shareable settings preset file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetExportScope {
    Controls,
    Ui,
    Both,
}

impl PresetExportScope {
    pub fn default_filename(self) -> &'static str {
        match self {
            PresetExportScope::Controls => "kiu-controls-preset.toml",
            PresetExportScope::Ui => "kiu-ui-preset.toml",
            PresetExportScope::Both => "kiu-controls-and-ui-preset.toml",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PresetExportScope::Controls => "Controls",
            PresetExportScope::Ui => "UI & HUD",
            PresetExportScope::Both => "Controls & UI",
        }
    }
}

fn default_preset_version() -> u32 {
    1
}

/// Shareable Keyboard, Mouse, Controller, Gyro, Camera, and Touch control settings.
/// Excludes local machine/hardware paths (ROM path, DSU host/port, SDL toggle, renderer).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ControlsPreset {
    pub keys: Keys,
    pub flight_keys: Keys,
    pub pad: PadButtons,
    pub flight_pad: PadButtons,
    pub air_aim_speed: f32,
    pub land_aim_speed: f32,
    pub mouse_acceleration: bool,
    pub invert_air_aim_x: bool,
    pub invert_air_aim_y: bool,
    pub invert_land_aim_x: bool,
    pub invert_land_aim_y: bool,
    #[serde(default = "default_land_camera_mode", deserialize_with = "or_default_land_camera_mode")]
    pub land_camera_mode: CameraPanMode,
    #[serde(default = "default_sprint_mode", deserialize_with = "or_default_sprint_mode")]
    pub sprint_mode: SprintMode,
    #[serde(default, deserialize_with = "or_default")]
    pub pad_sprint_mode: SprintMode,
    pub walk_by_default: bool,
    pub scroll_wheel_zoom: bool,
    pub menu_mouse_hover: bool,
    pub recapture_mouse: bool,
    #[serde(default = "default_true")]
    pub expand_land_pitch: bool,
    #[serde(default = "default_unit_scale")]
    pub land_camera_distance: f32,
    pub land_fov_offset: f32,
    #[serde(default)]
    pub air_fov_offset: f32,
    pub air_manual_barrel_roll: bool,
    pub reposition_dash_lock_on_only: bool,
    #[serde(default, deserialize_with = "or_default")]
    pub pad_stick_camera_mode: CameraPanMode,
    #[serde(default, deserialize_with = "or_default")]
    pub pad_gyro_camera_mode: CameraPanMode,
    pub pad_gyro_menu_pointer: bool,
    #[serde(deserialize_with = "or_default")]
    pub pad_labels: ButtonLabels,
    #[serde(default, deserialize_with = "or_default")]
    pub button_prompts: ButtonPromptStyle,
    pub pad_air_speed: f32,
    pub pad_land_speed: f32,
    pub pad_deadzone: f32,
    pub pad_invert_air_x: bool,
    pub pad_invert_air_y: bool,
    pub pad_invert_land_x: bool,
    pub pad_invert_land_y: bool,
    pub pad_gyro: bool,
    #[serde(default, deserialize_with = "or_default")]
    pub pad_gyro_space: GyroSpace,
    pub pad_gyro_speed: f32,
    #[serde(deserialize_with = "or_default")]
    pub touch_overlay: TouchOverlayMode,
    pub touch_fire_while_aiming: bool,
    #[serde(default = "default_unit_scale")]
    pub touch_scale: f32,
    #[serde(default = "default_touch_opacity")]
    pub touch_opacity: f32,
    pub touch_left_handed: bool,
    pub touch_separate_fire: bool,
    #[serde(default = "default_true")]
    pub touch_show_sprint_pill: bool,
    pub touch_show_free_cam_pill: bool,
}

impl Default for ControlsPreset {
    fn default() -> Self {
        Self::from_settings(&Settings::default())
    }
}

impl ControlsPreset {
    pub fn from_settings(s: &Settings) -> Self {
        Self {
            keys: s.keys.clone(),
            flight_keys: s.flight_keys.clone(),
            pad: s.pad.clone(),
            flight_pad: s.flight_pad.clone(),
            air_aim_speed: s.air_aim_speed,
            land_aim_speed: s.land_aim_speed,
            mouse_acceleration: s.mouse_acceleration,
            invert_air_aim_x: s.invert_air_aim_x,
            invert_air_aim_y: s.invert_air_aim_y,
            invert_land_aim_x: s.invert_land_aim_x,
            invert_land_aim_y: s.invert_land_aim_y,
            land_camera_mode: s.land_camera_mode,
            sprint_mode: s.sprint_mode,
            pad_sprint_mode: s.pad_sprint_mode,
            walk_by_default: s.walk_by_default,
            scroll_wheel_zoom: s.scroll_wheel_zoom,
            menu_mouse_hover: s.menu_mouse_hover,
            recapture_mouse: s.recapture_mouse,
            expand_land_pitch: s.expand_land_pitch,
            land_camera_distance: s.land_camera_distance,
            land_fov_offset: s.land_fov_offset,
            air_fov_offset: s.air_fov_offset,
            air_manual_barrel_roll: s.air_manual_barrel_roll,
            reposition_dash_lock_on_only: s.reposition_dash_lock_on_only,
            pad_stick_camera_mode: s.pad_stick_camera_mode,
            pad_gyro_camera_mode: s.pad_gyro_camera_mode,
            pad_gyro_menu_pointer: s.pad_gyro_menu_pointer,
            pad_labels: s.pad_labels,
            button_prompts: s.button_prompts,
            pad_air_speed: s.pad_air_speed,
            pad_land_speed: s.pad_land_speed,
            pad_deadzone: s.pad_deadzone,
            pad_invert_air_x: s.pad_invert_air_x,
            pad_invert_air_y: s.pad_invert_air_y,
            pad_invert_land_x: s.pad_invert_land_x,
            pad_invert_land_y: s.pad_invert_land_y,
            pad_gyro: s.pad_gyro,
            pad_gyro_space: s.pad_gyro_space,
            pad_gyro_speed: s.pad_gyro_speed,
            touch_overlay: s.touch_overlay,
            touch_fire_while_aiming: s.touch_fire_while_aiming,
            touch_scale: s.touch_scale,
            touch_opacity: s.touch_opacity,
            touch_left_handed: s.touch_left_handed,
            touch_separate_fire: s.touch_separate_fire,
            touch_show_sprint_pill: s.touch_show_sprint_pill,
            touch_show_free_cam_pill: s.touch_show_free_cam_pill,
        }
    }

    pub fn apply_to(&self, s: &mut Settings) {
        s.keys = self.keys.clone();
        s.flight_keys = self.flight_keys.clone();
        s.pad = self.pad.clone();
        s.flight_pad = self.flight_pad.clone();
        s.air_aim_speed = self.air_aim_speed;
        s.land_aim_speed = self.land_aim_speed;
        s.mouse_acceleration = self.mouse_acceleration;
        s.invert_air_aim_x = self.invert_air_aim_x;
        s.invert_air_aim_y = self.invert_air_aim_y;
        s.invert_land_aim_x = self.invert_land_aim_x;
        s.invert_land_aim_y = self.invert_land_aim_y;
        s.land_camera_mode = self.land_camera_mode;
        s.sprint_mode = self.sprint_mode;
        s.pad_sprint_mode = self.pad_sprint_mode;
        s.walk_by_default = self.walk_by_default;
        s.scroll_wheel_zoom = self.scroll_wheel_zoom;
        s.menu_mouse_hover = self.menu_mouse_hover;
        s.recapture_mouse = self.recapture_mouse;
        s.expand_land_pitch = self.expand_land_pitch;
        s.land_camera_distance = self.land_camera_distance;
        s.land_fov_offset = self.land_fov_offset;
        s.air_fov_offset = self.air_fov_offset;
        s.air_manual_barrel_roll = self.air_manual_barrel_roll;
        s.reposition_dash_lock_on_only = self.reposition_dash_lock_on_only;
        s.pad_stick_camera_mode = self.pad_stick_camera_mode;
        s.pad_gyro_camera_mode = self.pad_gyro_camera_mode;
        s.pad_gyro_menu_pointer = self.pad_gyro_menu_pointer;
        s.pad_labels = self.pad_labels;
        s.button_prompts = self.button_prompts;
        s.pad_air_speed = self.pad_air_speed;
        s.pad_land_speed = self.pad_land_speed;
        s.pad_deadzone = self.pad_deadzone;
        s.pad_invert_air_x = self.pad_invert_air_x;
        s.pad_invert_air_y = self.pad_invert_air_y;
        s.pad_invert_land_x = self.pad_invert_land_x;
        s.pad_invert_land_y = self.pad_invert_land_y;
        s.pad_gyro = self.pad_gyro;
        s.pad_gyro_space = self.pad_gyro_space;
        s.pad_gyro_speed = self.pad_gyro_speed;
        s.touch_overlay = self.touch_overlay;
        s.touch_fire_while_aiming = self.touch_fire_while_aiming;
        s.touch_scale = self.touch_scale;
        s.touch_opacity = self.touch_opacity;
        s.touch_left_handed = self.touch_left_handed;
        s.touch_separate_fire = self.touch_separate_fire;
        s.touch_show_sprint_pill = self.touch_show_sprint_pill;
        s.touch_show_free_cam_pill = self.touch_show_free_cam_pill;
    }
}

/// Shareable HUD layout, text colors, reticle scale, screen layout, and overlay UI settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiPreset {
    pub hud: HudSettings,
    #[serde(deserialize_with = "or_default")]
    pub layout: Screens,
    #[serde(deserialize_with = "or_default")]
    pub top_shape: TopShape,
    #[serde(default = "default_unit_scale")]
    pub reticle_scale: f32,
    pub show_fps: bool,
    pub show_controls: bool,
    #[serde(default, deserialize_with = "or_default")]
    pub achievement_popups: AchievementPopupMode,
}

impl Default for UiPreset {
    fn default() -> Self {
        Self::from_settings(&Settings::default())
    }
}

impl UiPreset {
    pub fn from_settings(s: &Settings) -> Self {
        Self {
            hud: s.hud.clone(),
            layout: s.layout,
            top_shape: s.top_shape,
            reticle_scale: s.reticle_scale,
            show_fps: s.show_fps,
            show_controls: s.show_controls,
            achievement_popups: s.achievement_popups,
        }
    }

    pub fn apply_to(&self, s: &mut Settings) {
        s.hud = self.hud.clone();
        s.layout = self.layout;
        s.top_shape = self.top_shape;
        s.reticle_scale = self.reticle_scale;
        s.show_fps = self.show_fps;
        s.show_controls = self.show_controls;
        s.achievement_popups = self.achievement_popups;
    }
}

/// Portable TOML preset envelope for exporting/importing Controller and/or UI settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingsPreset {
    #[serde(default = "default_preset_version")]
    pub format_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controls: Option<ControlsPreset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui: Option<UiPreset>,
}

impl Settings {
    /// Serializes the selected portable sections (`Controls`, `Ui`, or `Both`) as a pretty TOML
    /// preset string suitable for sharing or backup.
    pub fn export_preset_toml(&self, scope: PresetExportScope) -> Result<String, String> {
        let preset = SettingsPreset {
            format_version: default_preset_version(),
            controls: matches!(scope, PresetExportScope::Controls | PresetExportScope::Both)
                .then(|| ControlsPreset::from_settings(self)),
            ui: matches!(scope, PresetExportScope::Ui | PresetExportScope::Both)
                .then(|| UiPreset::from_settings(self)),
        };
        let body = toml::to_string_pretty(&preset)
            .map_err(|e| format!("Failed to serialize preset: {e}"))?;
        Ok(format!(
            "# Kid Icarus: Uprising Recompiled — {} Preset\n{body}",
            scope.label()
        ))
    }

    /// Parses and applies a TOML preset exported by [`Settings::export_preset_toml`].
    /// Only sections present in the file (`[controls]` and/or `[ui]`) are overwritten;
    /// local machine settings (ROM path, graphics backend, audio, saves, nickname) are untouched.
    pub fn import_preset_str(&mut self, text: &str) -> Result<String, String> {
        let preset: SettingsPreset =
            toml::from_str(text).map_err(|e| format!("Invalid preset TOML: {e}"))?;
        if preset.controls.is_none() && preset.ui.is_none() {
            return Err(
                "No [controls] or [ui] section found in this preset file.".to_owned(),
            );
        }
        let mut applied = Vec::new();
        if let Some(controls) = &preset.controls {
            controls.apply_to(self);
            applied.push("Controls");
        }
        if let Some(ui) = &preset.ui {
            ui.apply_to(self);
            applied.push("UI & HUD");
        }
        self.clamp_in_place();
        self.hud.seed_custom_layouts();
        Ok(format!("Imported {} settings", applied.join(" & ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_come_back_as_they_were_saved() {
        let mut settings =
            Settings { games: Some("/games".into()), show_fps: true, layout: Screens::TopOnly, language: Language::German, ..Settings::default() };
        settings.keys.a = KeyBind::Key(KeyCode::KeyK);
        settings.pad.a = Button::South;
        let text = toml::to_string_pretty(&settings).unwrap();
        assert_eq!(toml::from_str::<Settings>(&text).unwrap(), settings);
    }

    #[test]
    fn a_value_this_build_does_not_know_keeps_the_others() {
        let settings: Settings = toml::from_str("show_fps = true\nlayout = \"three_screens\"\nfilter = \"crt\"\n").unwrap();
        assert!(settings.show_fps);
        assert_eq!(settings.layout, Screens::default());
        assert_eq!(settings.filter, Filter::default());
    }

    #[test]
    fn missing_fields_take_their_defaults() {
        let settings: Settings = toml::from_str("show_fps = true\n[keys]\na = \"KeyK\"\n").unwrap();
        assert!(settings.show_fps);
        assert_eq!(settings.keys.a, KeyBind::Key(KeyCode::KeyK));
        assert_eq!(settings.keys.b, Keys::default().b);
        assert_eq!(settings.scale, 3);
        assert_eq!(settings.layout, Screens::Auto);
    }

    #[test]
    fn layouts_go_round() {
        let mut layout = Screens::Stacked;
        for _ in 0..Screens::ALL.len() {
            layout = layout.next();
        }
        assert_eq!(layout, Screens::Stacked);
    }

    #[test]
    fn rom_path_roundtrips_and_defaults_to_none() {
        let missing: Settings = toml::from_str("show_fps = false\n").unwrap();
        assert_eq!(missing.rom_path, None);

        let settings = Settings {
            rom_path: Some(PathBuf::from("/roms/kiu_usa.cci")),
            ..Settings::default()
        };
        let text = toml::to_string_pretty(&settings).unwrap();
        let loaded: Settings = toml::from_str(&text).unwrap();
        assert_eq!(loaded.rom_path, Some(PathBuf::from("/roms/kiu_usa.cci")));
    }

    /// settings saved before the font could be chosen load with the search
    /// left to choose, and a chosen font comes back as it was saved.
    #[test]
    fn font_path_roundtrips_and_defaults_to_the_search() {
        let older: Settings = toml::from_str("show_fps = false\nbackground_opacity = 0.5\n").unwrap();
        assert_eq!(older.font_path, None);
        assert_eq!(older.background_opacity, 0.5);

        let settings = Settings { font_path: Some(PathBuf::from("/userdata/fonts/NotoSansCJK-Medium.ttc")), ..Settings::default() };
        let text = toml::to_string_pretty(&settings).unwrap();
        let loaded: Settings = toml::from_str(&text).unwrap();
        assert_eq!(loaded.font_path, settings.font_path);
        let cleared: Settings = toml::from_str(&toml::to_string_pretty(&Settings::default()).unwrap()).unwrap();
        assert_eq!(cleared.font_path, None);
    }

    #[test]
    fn fps_limit_roundtrips_and_falls_back_on_unknown() {
        for limit in FpsLimit::ALL {
            let settings = Settings { fps_limit: limit, ..Settings::default() };
            let text = toml::to_string_pretty(&settings).unwrap();
            let loaded: Settings = toml::from_str(&text).unwrap();
            assert_eq!(loaded.fps_limit, limit);
            assert_eq!(limit.hz().is_none(), limit == FpsLimit::Uncapped);
        }
        let unknown: Settings = toml::from_str("fps_limit = \"fps999\"\n").unwrap();
        assert_eq!(unknown.fps_limit, FpsLimit::Fps60);
    }

    #[test]
    fn native_60fps_roundtrips_and_defaults_false_when_missing() {
        let legacy: Settings = toml::from_str("fps_limit = \"fps60\"\n").unwrap();
        assert!(!legacy.native_60fps);

        for enabled in [false, true] {
            let settings = Settings { native_60fps: enabled, ..Settings::default() };
            let text = toml::to_string_pretty(&settings).unwrap();
            let loaded: Settings = toml::from_str(&text).unwrap();
            assert_eq!(loaded.native_60fps, enabled);
        }
    }

    /// `settings` as a config saved before vehicle actions and Flight bindings existed.
    fn saved_before_flight_bindings(settings: &Settings) -> String {
        let mut value = toml::Value::try_from(settings).unwrap();
        let table = value.as_table_mut().unwrap();
        table.remove("flight_keys");
        table.remove("flight_pad");
        for set in ["keys", "pad"] {
            let set = table.get_mut(set).unwrap().as_table_mut().unwrap();
            set.remove("exit_vehicle");
            set.remove("vehicle_special");
        }
        table.get_mut("pad").unwrap().as_table_mut().unwrap().remove("center_camera");
        toml::to_string(&value).unwrap()
    }

    #[test]
    fn older_bindings_migrate_without_changing_how_anything_plays() {
        let mut old = Settings::default();
        old.keys.circle_up = KeyBind::Key(KeyCode::KeyI);
        old.keys.down = KeyBind::Key(KeyCode::KeyG);
        old.keys.l = KeyBind::Mouse(MouseBind::Right);
        old.pad.a = Button::South;
        old.pad.b = Button::East;
        old.pad.sprint = Button::RightThumb;
        let loaded = Settings::from_toml_str(&saved_before_flight_bindings(&old)).unwrap();

        // nothing the player set is lost
        assert_eq!(loaded.keys.circle_up, KeyBind::Key(KeyCode::KeyI));
        assert_eq!(loaded.keys.down, KeyBind::Key(KeyCode::KeyG));
        assert_eq!(loaded.keys.l, KeyBind::Mouse(MouseBind::Right));
        assert_eq!((loaded.pad.a, loaded.pad.b, loaded.pad.sprint), (Button::South, Button::East, Button::RightThumb));
        // vehicles: the controller keeps tapping with the player's own B / A
        assert_eq!(loaded.pad.exit_vehicle, Button::East);
        assert_eq!(loaded.pad.vehicle_special, Button::South);
        // the keyboard gets F and Left Shift, which nothing else of theirs uses
        assert_eq!(loaded.keys.exit_vehicle, KeyBind::Key(KeyCode::KeyF));
        assert_eq!(loaded.keys.vehicle_special, KeyBind::Key(KeyCode::ShiftLeft));
        // Flight starts as their Ground bindings, so flying plays as it did
        assert_eq!(loaded.flight_keys, loaded.keys);
        assert_eq!(loaded.flight_pad, loaded.pad);
        let (ground, flying) = (loaded.live_keys(false), loaded.live_keys(true));
        for (idx, _) in Keys::KIU_COMBAT_ACTIONS.iter().chain(&Keys::KIU_MENU_ACTIONS).chain(&Keys::KIU_EXTRA_ACTIONS) {
            assert_eq!(ground.all()[*idx], flying.all()[*idx], "action {idx} changed in flight");
        }
        assert_eq!(loaded.live_pad(true).map(), loaded.pad.map());

        // and once saved, loading again changes nothing
        let resaved = Settings::from_toml_str(&toml::to_string(&loaded).unwrap()).unwrap();
        assert_eq!(resaved, loaded);
    }

    /// Loads a real settings.toml (`ZAKURO_SETTINGS_TOML=<path>`, only read) and checks no
    /// binding it had changes and flying plays as before.
    #[test]
    #[ignore]
    fn a_real_config_migrates_without_changes() {
        let path = std::env::var("ZAKURO_SETTINGS_TOML").expect("set ZAKURO_SETTINGS_TOML");
        let text = std::fs::read_to_string(path).unwrap();
        let raw: toml::Value = toml::from_str(&text).unwrap();
        let old: Settings = toml::from_str(&text).unwrap();
        let loaded = Settings::from_toml_str(&text).unwrap();
        for i in 0..29 {
            assert_eq!(loaded.keys.all()[i], old.keys.all()[i], "key {i}");
        }
        assert_eq!(loaded.pad.map(), old.pad.map());
        assert_eq!((loaded.pad.sprint, loaded.pad.free_camera), (old.pad.sprint, old.pad.free_camera));
        if raw.get("pad").and_then(|pad| pad.get("center_camera")).is_none() {
            assert_eq!(loaded.pad.center_camera, Button::LeftThumb, "Center Camera stays on L3");
        }
        if raw.get("flight_keys").is_none() {
            assert_eq!(loaded.live_keys(true).all()[..29], loaded.live_keys(false).all()[..29]);
            assert_eq!(loaded.live_pad(true), loaded.live_pad(false));
        }
        eprintln!(
            "exit vehicle: {:?} / {:?}, vehicle special: {:?} / {:?}",
            loaded.keys.exit_vehicle, loaded.pad.exit_vehicle, loaded.keys.vehicle_special, loaded.pad.vehicle_special
        );
    }

    #[test]
    fn controller_center_camera_defaults_to_l3_and_rebinds() {
        // the default, and configs saved while L3 was its fixed button, keep L3
        assert_eq!(PadButtons::default().center_camera, Button::LeftThumb);
        let mut old = Settings::default();
        old.pad.sprint = Button::RightTrigger;
        let loaded = Settings::from_toml_str(&saved_before_flight_bindings(&old)).unwrap();
        assert_eq!(loaded.pad.center_camera, Button::LeftThumb);
        assert_eq!(loaded.flight_pad.center_camera, Button::LeftThumb);
        let mut value = toml::Value::try_from(&Settings::default()).unwrap();
        for set in ["pad", "flight_pad"] {
            value.get_mut(set).unwrap().as_table_mut().unwrap().remove("center_camera");
        }
        let loaded = Settings::from_toml_str(&toml::to_string(&value).unwrap()).unwrap();
        assert_eq!((loaded.pad.center_camera, loaded.flight_pad.center_camera), (Button::LeftThumb, Button::LeftThumb));
        assert_eq!(Settings::from_toml_str("[pad]\na = \"South\"\n").unwrap().pad.center_camera, Button::LeftThumb);

        // rebinding moves it (and only it) off L3, and it saves
        let mut settings = Settings::default();
        let index = settings.pad.all_mut().iter().position(|(name, _)| *name == "Center camera").unwrap();
        assert!(PadButtons::KIU_GROUND_ACTIONS.iter().any(|&(idx, label, optional)| idx == index && label == "Center Camera" && optional));
        assert!(!PadButtons::KIU_FLIGHT_ACTIONS.iter().any(|&(idx, _, _)| idx == index));
        settings.pad_for_mut(false).rebind(index, Button::RightThumb);
        assert_eq!(settings.pad.center_camera, Button::RightThumb);
        assert_eq!(settings.pad.sprint, Button::LeftThumb, "Sprint keeps L3");
        assert!(!settings.pad.all_mut().iter().any(|(name, b)| *name != "Sprint / Dodge" && **b == Button::LeftThumb), "L3 is free");
        let loaded = Settings::from_toml_str(&toml::to_string(&settings).unwrap()).unwrap();
        assert_eq!(loaded.pad.center_camera, Button::RightThumb);
        settings.pad.rebind(index, Button::Unknown);
        let loaded = Settings::from_toml_str(&toml::to_string(&settings).unwrap()).unwrap();
        assert_eq!(loaded.pad.center_camera, Button::Unknown);

        // Ground-only: flying keeps its Ground button unless a Flight action takes that button
        settings.pad.center_camera = Button::North;
        assert_eq!(settings.live_pad(true).center_camera, Button::North);
        settings.flight_pad.y = Button::North;
        assert_eq!(settings.live_pad(true).center_camera, Button::Unknown);
        assert_eq!(settings.live_pad(false).center_camera, Button::North);
    }

    #[test]
    fn controller_center_camera_reports_what_takes_its_button() {
        let mut pad = PadButtons::default();
        assert_eq!(pad.center_camera_taken_by(false), None);
        // L3 is Sprint / Dodge's default button too, which takes it only when dedicated
        assert_eq!(pad.center_camera_taken_by(true), Some("Sprint / Dodge"));
        pad.free_camera = Button::LeftThumb;
        assert_eq!(pad.center_camera_taken_by(false), Some("Free Camera Pan"));
        pad.center_camera = pad.zr;
        assert_eq!(pad.center_camera_taken_by(false), Some("Fire / Attack"));
        pad.center_camera = Button::RightThumb;
        assert_eq!(pad.center_camera_taken_by(true), None);
        pad.center_camera = Button::Unknown;
        assert_eq!(pad.center_camera_taken_by(true), None);
    }

    #[test]
    fn a_backend_change_is_tried_once_and_kept_only_when_confirmed() {
        let mut settings = Settings::default();
        settings.renderer = Renderer::OpenGl;
        settings.choose_renderer(Renderer::Vulkan);
        assert_eq!(settings.renderer_trial, Some(Renderer::Vulkan));

        // the first launch tries it
        assert_eq!(settings.begin_renderer_trial(), RendererTrial::Trying { back_to: Renderer::Vulkan });
        assert_eq!(settings.renderer, Renderer::OpenGl);
        // a launch that was never confirmed (crashed, hung, closed on a black screen) goes back
        let saved = Settings::from_toml_str(&toml::to_string(&settings).unwrap()).unwrap();
        let mut next = saved.clone();
        assert_eq!(next.begin_renderer_trial(), RendererTrial::WentBack { failed: Renderer::OpenGl });
        assert_eq!((next.renderer, next.renderer_trial), (Renderer::Vulkan, None));
        assert_eq!(next.begin_renderer_trial(), RendererTrial::None);

        // confirmed: kept for good
        let mut kept = saved;
        kept.confirm_renderer();
        assert_eq!(kept.begin_renderer_trial(), RendererTrial::None);
        assert_eq!(kept.renderer, Renderer::OpenGl);
    }

    #[test]
    fn changing_the_backend_back_before_restarting_cancels_the_trial() {
        let mut settings = Settings::default();
        settings.renderer = Renderer::OpenGl;
        settings.choose_renderer(Renderer::Vulkan);
        settings.renderer = Renderer::Vulkan;
        settings.choose_renderer(Renderer::OpenGl);
        assert_eq!(settings.renderer_trial, None);
        assert_eq!(settings.begin_renderer_trial(), RendererTrial::None);
        // an older config without the fields has no trial
        assert_eq!(Settings::from_toml_str("renderer = \"opengl\"\n").unwrap().renderer_trial, None);
    }

    #[test]
    fn keyboard_vehicle_keys_avoid_keys_the_player_put_elsewhere() {
        let mut old = Settings::default();
        old.keys.l = KeyBind::Key(KeyCode::KeyF);
        old.keys.x = KeyBind::Key(KeyCode::ShiftLeft);
        old.keys.b = KeyBind::Key(KeyCode::KeyQ);
        old.keys.a = KeyBind::Key(KeyCode::KeyK);
        let loaded = Settings::from_toml_str(&saved_before_flight_bindings(&old)).unwrap();
        assert_eq!(loaded.keys.exit_vehicle, KeyBind::Key(KeyCode::KeyQ), "F fires, so exit goes on their B");
        assert_eq!(loaded.keys.vehicle_special, KeyBind::Key(KeyCode::KeyK), "Shift is X, so special goes on their A");
    }

    #[test]
    fn a_fresh_config_gets_the_default_vehicle_and_flight_bindings() {
        let loaded = Settings::from_toml_str("show_fps = true\n").unwrap();
        assert_eq!(loaded.keys.exit_vehicle, KeyBind::Key(KeyCode::KeyF));
        assert_eq!(loaded.pad.exit_vehicle, Button::South);
        assert_eq!(loaded.flight_keys, Keys::default());
        assert_eq!(loaded.flight_pad, PadButtons::default());
    }

    #[test]
    fn flight_bindings_round_trip_and_only_act_in_flight() {
        let mut settings = Settings::default();
        settings.flight_keys.circle_up = KeyBind::Key(KeyCode::KeyI);
        settings.flight_keys.sprint = KeyBind::Mouse(MouseBind::Right);
        settings.flight_pad.sprint = Button::RightTrigger;
        let loaded = Settings::from_toml_str(&toml::to_string(&settings).unwrap()).unwrap();
        assert_eq!(loaded, settings);

        let (ground, flying) = (loaded.live_keys(false), loaded.live_keys(true));
        assert_eq!(ground.circle_up, KeyBind::Key(KeyCode::KeyW));
        assert_eq!(flying.circle_up, KeyBind::Key(KeyCode::KeyI));
        assert_eq!(flying.sprint, KeyBind::Mouse(MouseBind::Right));
        // a Flight key takes its input off Ground-only actions while flying
        assert_eq!(ground.free_camera, KeyBind::Mouse(MouseBind::Right));
        assert_eq!(flying.free_camera, KeyBind::Unbound);
        // shared menu bindings stay Ground's
        assert_eq!(flying.start, ground.start);

        let (ground_pad, flying_pad) = (loaded.live_pad(false), loaded.live_pad(true));
        assert_eq!(ground_pad.r, Button::RightTrigger);
        assert_eq!(flying_pad.sprint, Button::RightTrigger);
        assert_eq!(flying_pad.r, Button::Unknown);
    }

    #[test]
    fn a_reset_or_rebind_touches_only_the_mode_being_edited() {
        let mut settings = Settings::default();
        settings.keys_for_mut(true).rebind(12, KeyBind::Key(KeyCode::KeyI));
        assert_eq!(settings.keys.circle_up, KeyBind::Key(KeyCode::KeyW));
        settings.keys_for_mut(false).rebind(12, KeyBind::Key(KeyCode::KeyO));
        *settings.keys_for_mut(false) = Keys::default();
        assert_eq!(settings.flight_keys.circle_up, KeyBind::Key(KeyCode::KeyI));
        settings.pad_for_mut(true).rebind(14, Button::RightTrigger);
        *settings.pad_for_mut(false) = PadButtons::default();
        assert_eq!(settings.flight_pad.sprint, Button::RightTrigger);
    }

    #[test]
    fn kiu_keyboard_action_groups_cover_all_bindings() {
        let mut keys = Keys::default();
        assert_eq!(keys.toggle_bottom, KeyBind::Key(KeyCode::F2));
        let total = keys.all_mut().len();
        let mut seen = vec![false; total];
        for &(idx, _) in Keys::KIU_COMBAT_ACTIONS
            .iter()
            .chain(&Keys::KIU_VEHICLE_ACTIONS)
            .chain(&Keys::KIU_MENU_ACTIONS)
            .chain(&Keys::KIU_EXTRA_ACTIONS)
        {
            assert!(!seen[idx], "duplicate KIU keyboard action index {idx}");
            seen[idx] = true;
        }
        assert!(seen.into_iter().all(|v| v), "every Keys::all_mut() entry should appear in a KIU group");
    }

    #[test]
    fn window_mode_roundtrips_and_migrates_legacy_fullscreen() {
        for mode in WindowMode::ALL {
            let mut s = Settings { window_mode: mode, ..Settings::default() };
            s.fullscreen = mode.is_fullscreen_like();
            let text = toml::to_string_pretty(&s).unwrap();
            let loaded = Settings::from_toml_str(&text).unwrap();
            assert_eq!(loaded.window_mode, mode);
            assert_eq!(loaded.fullscreen, mode.is_fullscreen_like());
        }
        let legacy = Settings::from_toml_str("fullscreen = true\n").unwrap();
        assert_eq!(legacy.window_mode, WindowMode::Borderless);
        assert!(legacy.fullscreen);

        let unknown = Settings::from_toml_str("window_mode = \"vr_dome\"\n").unwrap();
        assert_eq!(unknown.window_mode, WindowMode::Windowed);
    }

    #[test]
    fn top_shape_widescreen_names_widths_and_serde() {
        assert_eq!(TopShape::default(), TopShape::Wide16x9);
        assert_eq!(Settings::default().top_shape, TopShape::Wide16x9);
        assert!(Settings::default().widescreen_default_migrated);
        assert_eq!(Settings::default().hud_scale, 1.0);
        assert_eq!(Settings::default().reticle_scale, 1.0);
        assert!(Settings::default().expand_land_pitch);
        assert_eq!(TopShape::Classic4x3.name(), "4:3 (CRT / Classic)");
        assert_eq!(TopShape::Console.name(), "5:3 (Original 3DS)");
        assert_eq!(TopShape::Wide16x10.name(), "16:10 (Steam Deck / Widescreen)");
        assert_eq!(TopShape::Wide16x9.name(), "16:9 Widescreen");
        assert_eq!(TopShape::Wide21x9.name(), "21:9 Ultrawide");
        assert!((TopShape::Classic4x3.width() - 320.0).abs() < 1e-4);
        assert!((TopShape::Console.width() - 400.0).abs() < 1e-4);
        assert!((TopShape::Wide16x10.width() - (240.0 * 16.0 / 10.0)).abs() < 1e-4);
        assert!((TopShape::Wide16x9.width() - (240.0 * 16.0 / 9.0)).abs() < 1e-4);
        assert!((TopShape::Wide21x9.width() - 560.0).abs() < 1e-4);
        assert!((TopShape::MatchDisplay.width_for_viewport(1024, 768) - 320.0).abs() < 1e-4);

        // Legacy v0.2.x settings.toml with `top_shape = "console"` and no migration flag upgrades once to 16:9.
        let legacy = Settings::from_toml_str("top_shape = \"console\"\n").unwrap();
        assert_eq!(legacy.top_shape, TopShape::Wide16x9);
        assert!(legacy.widescreen_default_migrated);
        assert_eq!(legacy.hud_scale, 1.0);
        assert_eq!(legacy.reticle_scale, 1.0);
        assert!(legacy.expand_land_pitch);

        // Explicit choice of 5:3 / 16:10 / 16:9 / 21:9 after migration roundtrips and stays preserved.
        for shape in TopShape::ALL {
            let mut s = Settings::default();
            s.top_shape = shape;
            s.hud_scale = 0.85;
            s.reticle_scale = 1.25;
            s.expand_land_pitch = false;
            let text = toml::to_string_pretty(&s).unwrap();
            let loaded = Settings::from_toml_str(&text).unwrap();
            assert_eq!(loaded.top_shape, shape);
            assert!((loaded.hud_scale - 0.85).abs() < 1e-6);
            assert!((loaded.reticle_scale - 1.25).abs() < 1e-6);
            assert!(!loaded.expand_land_pitch);
        }
        // RecompLauncher TOML literal `top_shape = "wide16x10"` parses directly to Wide16x10.
        let deck = Settings::from_toml_str("top_shape = \"wide16x10\"\n").unwrap();
        assert_eq!(deck.top_shape, TopShape::Wide16x10);

        // Out-of-range and non-finite reticle_scale values clamp safely.
        assert!(
            (Settings::from_toml_str("reticle_scale = 0.1\n").unwrap().reticle_scale
                - kiu_common::RETICLE_SCALE_MIN)
                .abs()
                < 1e-6
        );
        assert!(
            (Settings::from_toml_str("reticle_scale = 3.0\n").unwrap().reticle_scale
                - kiu_common::RETICLE_SCALE_MAX)
                .abs()
                < 1e-6
        );
        assert!(
            (Settings::from_toml_str("reticle_scale = nan\n").unwrap().reticle_scale - 1.0).abs()
                < 1e-6
        );
        assert!(
            (Settings::from_toml_str("reticle_scale = inf\n").unwrap().reticle_scale - 1.0).abs()
                < 1e-6
        );
    }

    #[test]
    fn land_camera_distance_fov_and_wheel_zoom_roundtrip_and_clamp() {
        let def = Settings::default();
        assert!((def.land_camera_distance - 1.0).abs() < 1e-6);
        assert!((def.land_fov_offset - 0.0).abs() < 1e-6);
        assert!((def.air_fov_offset - 0.0).abs() < 1e-6);
        assert!(!def.scroll_wheel_zoom);
        assert!(!def.menu_mouse_hover);

        // Legacy TOML without the new keys defaults cleanly.
        let legacy = Settings::from_toml_str("show_fps = true\n").unwrap();
        assert!((legacy.land_camera_distance - 1.0).abs() < 1e-6);
        assert!((legacy.land_fov_offset - 0.0).abs() < 1e-6);
        assert!((legacy.air_fov_offset - 0.0).abs() < 1e-6);
        assert!(!legacy.scroll_wheel_zoom);
        assert!(!legacy.menu_mouse_hover);

        // Out-of-range and NaN TOML values clamp safely.
        let bad = Settings::from_toml_str(
            "land_camera_distance = 9.0\nland_fov_offset = -99.0\nair_fov_offset = 99.0\nscroll_wheel_zoom = true\n",
        )
        .unwrap();
        assert!((bad.land_camera_distance - kiu_common::LAND_CAMERA_DISTANCE_MAX).abs() < 1e-6);
        assert!((bad.land_fov_offset - kiu_common::LAND_FOV_OFFSET_MIN_DEG).abs() < 1e-6);
        assert!((bad.air_fov_offset - kiu_common::AIR_FOV_OFFSET_MAX_DEG).abs() < 1e-6);
        assert!(bad.scroll_wheel_zoom);

        let nan_vals =
            Settings::from_toml_str("land_camera_distance = nan\nland_fov_offset = inf\nair_fov_offset = nan\n").unwrap();
        assert!((nan_vals.land_camera_distance - 1.0).abs() < 1e-6);
        assert!((nan_vals.land_fov_offset - 0.0).abs() < 1e-6);
        assert!((nan_vals.air_fov_offset - 0.0).abs() < 1e-6);

        // Round-trip serialization preserves explicit custom choices.
        let mut custom = Settings::default();
        custom.land_camera_distance = 1.45;
        custom.land_fov_offset = 14.0;
        custom.air_fov_offset = 15.0;
        custom.scroll_wheel_zoom = true;
        custom.menu_mouse_hover = true;
        let text = toml::to_string_pretty(&custom).unwrap();
        let loaded = Settings::from_toml_str(&text).unwrap();
        assert!((loaded.land_camera_distance - 1.45).abs() < 1e-6);
        assert!((loaded.land_fov_offset - 14.0).abs() < 1e-6);
        assert!((loaded.air_fov_offset - 15.0).abs() < 1e-6);
        assert!(loaded.scroll_wheel_zoom);
        assert!(loaded.menu_mouse_hover);
    }

    #[test]
    fn post_fx_settings_roundtrip_presets_and_clamp() {
        use zakuro_gpu::{DofMode, MeshTessMode, PostFxConfig, PostFxPreset, ShadowMode, ToneMapMode};

        // Default is the recommended Nintendo Crisp preset.
        let def = Settings::default();
        assert_eq!(def.post_fx, PostFxConfig::nintendo_crisp());
        assert_eq!(def.post_fx.preset, PostFxPreset::NintendoCrisp);
        assert_eq!(def.post_fx.shadow_mode, ShadowMode::Full3d);
        assert_eq!(def.post_fx.tess_mode, MeshTessMode::Balanced);
        assert!(def.post_fx.any_active());
        assert!(def.post_fx.shadows_active());
        assert!(def.post_fx.shadow_map_active());
        assert!(def.post_fx.pbr_active());
        assert!(def.post_fx.ssgi_active());
        assert!(def.post_fx.tess_active());

        // Legacy TOML without `[post_fx]` loads cleanly with default Nintendo Crisp.
        let legacy = Settings::from_toml_str("show_fps = true\n").unwrap();
        assert_eq!(legacy.post_fx, PostFxConfig::nintendo_crisp());

        // Out-of-range and NaN TOML values sanitize safely and mark Custom when divergent.
        let bad = Settings::from_toml_str(
            "[post_fx]\ngtao_enabled = true\ngtao_strength = 99.0\nbloom_strength = -5.0\nvibrance = nan\ndof_mode = \"cinematic\"\ndof_strength = inf\nshadow_mode = \"contact_only\"\nshadow_strength = 99.0\nshadow_softness = -2.0\npbr_strength = 99.0\npbr_bump_strength = -1.0\npbr_pom_strength = nan\nssgi_strength = 99.0\n",
        )
        .unwrap();
        assert!((bad.post_fx.gtao_strength - 1.5).abs() < 1e-6);
        assert!((bad.post_fx.bloom_strength - 0.0).abs() < 1e-6);
        assert!((bad.post_fx.vibrance - PostFxConfig::nintendo_crisp().vibrance).abs() < 1e-6);
        assert_eq!(bad.post_fx.dof_mode, DofMode::Cinematic);
        assert!((bad.post_fx.dof_strength - PostFxConfig::nintendo_crisp().dof_strength).abs() < 1e-6);
        assert_eq!(bad.post_fx.shadow_mode, ShadowMode::ContactOnly);
        assert!((bad.post_fx.shadow_strength - 1.5).abs() < 1e-6);
        assert!((bad.post_fx.shadow_softness - 0.25).abs() < 1e-6);
        assert!((bad.post_fx.pbr_strength - 1.5).abs() < 1e-6);
        assert!((bad.post_fx.pbr_bump_strength - 0.0).abs() < 1e-6);
        assert!((bad.post_fx.pbr_pom_strength - PostFxConfig::nintendo_crisp().pbr_pom_strength).abs() < 1e-6);
        assert!((bad.post_fx.ssgi_strength - 1.5).abs() < 1e-6);
        assert_eq!(bad.post_fx.preset, PostFxPreset::Custom);

        // Built-in presets round-trip accurately through TOML.
        for preset in [PostFxPreset::Off, PostFxPreset::NintendoCrisp, PostFxPreset::Cinematic] {
            let mut s = Settings::default();
            s.post_fx = PostFxConfig::from_preset(preset);
            let text = toml::to_string_pretty(&s).unwrap();
            let loaded = Settings::from_toml_str(&text).unwrap();
            assert_eq!(loaded.post_fx.preset, preset);
            assert_eq!(loaded.post_fx.any_active(), preset != PostFxPreset::Off);
            assert_eq!(loaded.post_fx.shadows_active(), preset != PostFxPreset::Off);
            assert_eq!(loaded.post_fx.pbr_active(), preset != PostFxPreset::Off);
            assert_eq!(loaded.post_fx.ssgi_active(), preset != PostFxPreset::Off);
        }

        // Custom mix preserves exact user controls.
        let mut custom = Settings::default();
        custom.post_fx.tonemap = ToneMapMode::Off;
        custom.post_fx.gtao_strength = 1.1;
        custom.post_fx.dof_mode = DofMode::Off;
        custom.post_fx.shadow_mode = ShadowMode::ContactOnly;
        custom.post_fx.shadow_strength = 1.05;
        custom.post_fx.shadow_softness = 1.45;
        custom.post_fx.sync_preset_label();
        assert_eq!(custom.post_fx.preset, PostFxPreset::Custom);
        let text = toml::to_string_pretty(&custom).unwrap();
        let loaded = Settings::from_toml_str(&text).unwrap();
        assert_eq!(loaded.post_fx.preset, PostFxPreset::Custom);
        assert_eq!(loaded.post_fx.tonemap, ToneMapMode::Off);
        assert!((loaded.post_fx.gtao_strength - 1.1).abs() < 1e-6);
        assert_eq!(loaded.post_fx.dof_mode, DofMode::Off);
        assert_eq!(loaded.post_fx.shadow_mode, ShadowMode::ContactOnly);
        assert!((loaded.post_fx.shadow_strength - 1.05).abs() < 1e-6);
        assert!((loaded.post_fx.shadow_softness - 1.45).abs() < 1e-6);
    }

    #[test]
    fn sprint_mode_and_bindings_roundtrip_and_default_backwards_compatibly() {
        // Legacy settings.toml without sprint_mode / pad_sprint_mode / keys.sprint / pad.sprint loads cleanly.
        let legacy = Settings::from_toml_str("show_fps = true\n[keys]\na = \"Enter\"\n[pad]\na = \"East\"\n").unwrap();
        assert_eq!(legacy.sprint_mode, SprintMode::Classic);
        assert_eq!(legacy.pad_sprint_mode, SprintMode::Classic);
        assert!(!legacy.air_manual_barrel_roll);
        assert!(!legacy.reposition_dash_lock_on_only);
        assert!(!legacy.sprint_mode.is_dedicated());
        assert_eq!(legacy.keys.sprint, KeyBind::Key(KeyCode::ShiftLeft));
        assert_eq!(legacy.pad.sprint, Button::LeftThumb);

        // Unknown future sprint_mode / pad_sprint_mode values fall back cleanly to Classic.
        let unknown = Settings::from_toml_str("sprint_mode = \"turbo_dash\"\npad_sprint_mode = \"warp\"\n").unwrap();
        assert_eq!(unknown.sprint_mode, SprintMode::Classic);
        assert_eq!(unknown.pad_sprint_mode, SprintMode::Classic);

        // Legacy `persistent_toggle` values deserialize seamlessly into `ToggleButton`.
        let alias = Settings::from_toml_str("sprint_mode = \"persistent_toggle\"\n").unwrap();
        assert_eq!(alias.sprint_mode, SprintMode::ToggleButton);

        // Keyboard & Controller sprint modes roundtrip independently through TOML.
        for mode in SprintMode::ALL {
            let other = match mode {
                SprintMode::Classic => SprintMode::ToggleButton,
                SprintMode::HoldButton => SprintMode::Classic,
                SprintMode::ToggleButton => SprintMode::HoldButton,
            };
            let mut s = Settings {
                sprint_mode: mode,
                pad_sprint_mode: other,
                air_manual_barrel_roll: mode == SprintMode::HoldButton,
                reposition_dash_lock_on_only: mode == SprintMode::ToggleButton,
                ..Settings::default()
            };
            s.keys.sprint = KeyBind::Key(KeyCode::KeyV);
            s.pad.sprint = Button::LeftTrigger;
            let text = toml::to_string_pretty(&s).unwrap();
            let loaded = Settings::from_toml_str(&text).unwrap();
            assert_eq!(loaded.sprint_mode, mode);
            assert_eq!(loaded.pad_sprint_mode, other);
            assert_eq!(loaded.air_manual_barrel_roll, mode == SprintMode::HoldButton);
            assert_eq!(loaded.reposition_dash_lock_on_only, mode == SprintMode::ToggleButton);
            assert_eq!(loaded.keys.sprint, KeyBind::Key(KeyCode::KeyV));
            assert_eq!(loaded.pad.sprint, Button::LeftTrigger);
        }

        // The KIU gamepad groups cover every PadButtons::all_mut() entry without duplicates.
        let mut pad = PadButtons::default();
        let total = pad.all_mut().len();
        let mut seen = vec![false; total];
        for &(idx, _, _) in PadButtons::KIU_GROUND_ACTIONS
            .iter()
            .chain(&PadButtons::KIU_VEHICLE_ACTIONS)
            .chain(&PadButtons::KIU_SHARED_ACTIONS)
        {
            assert!(!seen[idx], "duplicate KIU gamepad action index {idx}");
            seen[idx] = true;
        }
        assert!(seen.into_iter().all(|v| v), "every PadButtons::all_mut() entry should appear in a KIU group");
    }

    #[test]
    fn keybind_legacy_toml_compatibility_and_mouse_bind_roundtrip() {
        // Legacy settings.toml with raw KeyCode names deserializes cleanly into KeyBind::Key(...)
        let legacy_toml = r#"
[keys]
a = "Enter"
b = "Backspace"
circle_up = "KeyW"
sprint = "ShiftLeft"
toggle_bottom = "F2"
"#;
        let legacy = Settings::from_toml_str(legacy_toml).unwrap();
        assert_eq!(legacy.keys.a, KeyBind::Key(KeyCode::Enter));
        assert_eq!(legacy.keys.b, KeyBind::Key(KeyCode::Backspace));
        assert_eq!(legacy.keys.circle_up, KeyBind::Key(KeyCode::KeyW));
        assert_eq!(legacy.keys.sprint, KeyBind::Key(KeyCode::ShiftLeft));
        assert_eq!(legacy.keys.toggle_bottom, KeyBind::Key(KeyCode::F2));

        // Serializing KeyBind::Key produces raw KeyCode strings (100% backwards-compatible format).
        let default_toml = toml::to_string_pretty(&Settings::default()).unwrap();
        assert!(default_toml.contains("circle_up = \"KeyW\""));
        assert!(default_toml.contains("sprint = \"ShiftLeft\""));
        assert!(default_toml.contains("a = \"Enter\""));

        // Every MouseBind variant serializes cleanly and round-trips through TOML.
        let mut s = Settings::default();
        s.keys.l = KeyBind::Mouse(MouseBind::Left);
        s.keys.up = KeyBind::Mouse(MouseBind::Right);
        s.keys.y = KeyBind::Mouse(MouseBind::Middle);
        s.keys.left = KeyBind::Mouse(MouseBind::Back);
        s.keys.right = KeyBind::Mouse(MouseBind::Forward);
        s.keys.down = KeyBind::Mouse(MouseBind::WheelDown);
        s.keys.r = KeyBind::Mouse(MouseBind::WheelUp);
        s.keys.sprint = KeyBind::Mouse(MouseBind::Other(6));

        assert!(s.keys.binds(MouseBind::Back));
        assert!(s.keys.binds(MouseBind::Forward));
        assert!(s.keys.binds(MouseBind::WheelUp));
        assert!(s.keys.binds(MouseBind::WheelDown));
        assert!(s.keys.binds(MouseBind::Other(6)));
        assert!(!s.keys.binds(MouseBind::Other(7)));

        let saved = toml::to_string_pretty(&s).unwrap();
        assert!(saved.contains("l = \"MouseLeft\""));
        assert!(saved.contains("up = \"MouseRight\""));
        assert!(saved.contains("y = \"MouseMiddle\""));
        assert!(saved.contains("left = \"MouseBack\""));
        assert!(saved.contains("right = \"MouseForward\""));
        assert!(saved.contains("down = \"MouseWheelDown\""));
        assert!(saved.contains("r = \"MouseWheelUp\""));
        assert!(saved.contains("sprint = \"MouseOther6\""));

        let loaded = Settings::from_toml_str(&saved).unwrap();
        assert_eq!(loaded.keys, s.keys);

        // Invalid MouseOther suffix is rejected cleanly.
        assert!(Settings::from_toml_str("[keys]\nleft = \"MouseOtherXYZ\"\n").is_err());
    }

    #[test]
    fn air_and_land_invert_settings_roundtrip_and_migrate_legacy_flags() {
        // Legacy combined invert flags migrate to both Air and Land when split keys are absent.
        let legacy = Settings::from_toml_str("invert_aim_y = true\npad_invert_x = true\n").unwrap();
        assert!(!legacy.invert_air_aim_x && !legacy.invert_land_aim_x);
        assert!(legacy.invert_air_aim_y && legacy.invert_land_aim_y);
        assert!(legacy.pad_invert_air_x && legacy.pad_invert_land_x);
        assert!(!legacy.pad_invert_air_y && !legacy.pad_invert_land_y);

        // Independent Air vs Land invert flags roundtrip cleanly without re-writing legacy keys.
        let mut s = Settings::default();
        s.invert_air_aim_y = true;
        s.invert_land_aim_x = true;
        s.pad_invert_air_y = true;
        s.pad_invert_land_x = true;
        let saved = toml::to_string_pretty(&s).unwrap();
        assert!(!saved.contains("invert_aim_y"));
        assert!(!saved.contains("pad_invert_x"));
        let loaded = Settings::from_toml_str(&saved).unwrap();
        assert!(loaded.invert_air_aim_y && !loaded.invert_land_aim_y);
        assert!(!loaded.invert_air_aim_x && loaded.invert_land_aim_x);
        assert!(loaded.pad_invert_air_y && !loaded.pad_invert_land_y);
        assert!(!loaded.pad_invert_air_x && loaded.pad_invert_land_x);
    }

    #[test]
    fn pad_rebind_allows_multi_button_mapping_and_optional_clear() {
        let mut pad = PadButtons::default();
        let confirm_btn = pad.a;
        assert_eq!(confirm_btn, Button::East);
        // Mapping Sprint / Dodge (index 14) to Confirm A's button keeps both bound to it.
        pad.rebind(14, confirm_btn);
        assert_eq!(pad.a, confirm_btn);
        assert_eq!(pad.sprint, confirm_btn);

        // Mapping Fire (L, index 4) to RB does not steal or clear Z-Target (R, index 5).
        pad.rebind(4, Button::RightTrigger);
        assert_eq!(pad.l, Button::RightTrigger);
        assert_eq!(pad.r, Button::RightTrigger);

        // Optional Free Camera Pan defaults to unbound and can be bound/cleared without affecting other slots.
        assert_eq!(pad.free_camera, Button::Unknown);
        pad.rebind(15, confirm_btn);
        assert_eq!(pad.free_camera, confirm_btn);
        assert_eq!(pad.a, confirm_btn);
        assert_eq!(pad.sprint, confirm_btn);
        pad.rebind(15, Button::Unknown);
        assert_eq!(pad.free_camera, Button::Unknown);
        assert_eq!(pad.a, confirm_btn);
        assert_eq!(pad.sprint, confirm_btn);
    }

    #[test]
    fn keys_camera_binds_rebind_multi_mapping_and_unbound_roundtrip() {
        let mut keys = Keys::default();
        assert_eq!(keys.free_camera, KeyBind::Mouse(MouseBind::Right));
        assert_eq!(keys.center_camera, KeyBind::Mouse(MouseBind::Middle));
        assert!(keys.binds(MouseBind::Right));
        assert!(!keys.binds_non_camera(MouseBind::Right));
        assert!(!keys.binds(KeyBind::Unbound));

        // Mapping Sprint / Dodge (index 23) to Confirm A's key keeps both bound to the same key.
        let confirm_key = keys.a;
        keys.rebind(23, confirm_key);
        assert_eq!(keys.a, confirm_key);
        assert_eq!(keys.sprint, confirm_key);

        // Binding Fire (L, index 4) to Right Click preserves Free Camera Pan (index 24) until explicitly cleared.
        keys.rebind(4, KeyBind::Mouse(MouseBind::Right));
        assert_eq!(keys.l, KeyBind::Mouse(MouseBind::Right));
        assert_eq!(keys.free_camera, KeyBind::Mouse(MouseBind::Right));

        // Rebinding Free Camera Pan to Left Alt works and roundtrips through TOML with Unbound center_camera.
        keys.rebind(24, KeyBind::Key(KeyCode::AltLeft));
        keys.rebind(25, KeyBind::Unbound);
        let mut s = Settings::default();
        s.keys = keys.clone();
        let saved = toml::to_string_pretty(&s).unwrap();
        let loaded = Settings::from_toml_str(&saved).unwrap();
        assert_eq!(loaded.keys.a, confirm_key);
        assert_eq!(loaded.keys.sprint, confirm_key);
        assert_eq!(loaded.keys.free_camera, KeyBind::Key(KeyCode::AltLeft));
        assert_eq!(loaded.keys.center_camera, KeyBind::Unbound);
    }

    #[test]
    fn camera_pan_modes_default_and_roundtrip_independently() {
        let legacy = Settings::from_toml_str("show_fps = true\n").unwrap();
        assert_eq!(legacy.land_camera_mode, CameraPanMode::AlwaysOn);
        assert!(!legacy.mouse_acceleration);
        assert_eq!(legacy.pad_stick_camera_mode, CameraPanMode::Hold);
        assert_eq!(legacy.pad_gyro_camera_mode, CameraPanMode::Hold);
        assert_eq!(legacy.pad_gyro_space, GyroSpace::Local);

        let mut s = Settings::default();
        assert_eq!(s.land_camera_mode, CameraPanMode::AlwaysOn);
        assert!(!s.mouse_acceleration);
        assert_eq!(s.pad_gyro_space, GyroSpace::Local);
        s.land_camera_mode = CameraPanMode::Toggle;
        s.mouse_acceleration = true;
        s.pad_stick_camera_mode = CameraPanMode::AlwaysOn;
        s.pad_gyro_camera_mode = CameraPanMode::Hold;
        s.pad_gyro_space = GyroSpace::Global;
        let saved = toml::to_string_pretty(&s).unwrap();
        let loaded = Settings::from_toml_str(&saved).unwrap();
        assert_eq!(loaded.land_camera_mode, CameraPanMode::Toggle);
        assert!(loaded.mouse_acceleration);
        assert_eq!(loaded.pad_stick_camera_mode, CameraPanMode::AlwaysOn);
        assert_eq!(loaded.pad_gyro_camera_mode, CameraPanMode::Hold);
        assert_eq!(loaded.pad_gyro_space, GyroSpace::Global);
        assert_eq!(GyroSpace::from_u8(GyroSpace::Local.to_u8()), GyroSpace::Local);
        assert_eq!(GyroSpace::from_u8(GyroSpace::Global.to_u8()), GyroSpace::Global);
    }

    #[test]
    fn kiu_usa_language_clamp_keeps_supported_and_resets_unsupported() {
        assert_eq!(Language::English.clamp_for_kiu_usa(), Language::English);
        assert_eq!(Language::French.clamp_for_kiu_usa(), Language::French);
        assert_eq!(Language::Spanish.clamp_for_kiu_usa(), Language::Spanish);
        assert_eq!(Language::German.clamp_for_kiu_usa(), Language::English);
        assert_eq!(Language::Italian.clamp_for_kiu_usa(), Language::English);
        assert_eq!(Language::Japanese.clamp_for_kiu_usa(), Language::English);
    }

    #[test]
    fn kiu_eur_language_clamp_and_program_dispatch() {
        for lang in Language::KIU_EUR {
            assert_eq!(lang.clamp_for_kiu_eur(), lang);
            assert_eq!(
                lang.clamp_for_kiu_program(kiu_common::KIU_EUR_PROGRAM_ID),
                lang
            );
        }
        for unsupported in [
            Language::Japanese,
            Language::ChineseSimplified,
            Language::Korean,
            Language::Dutch,
            Language::Portuguese,
            Language::Russian,
            Language::ChineseTraditional,
        ] {
            assert_eq!(unsupported.clamp_for_kiu_eur(), Language::English);
            assert_eq!(
                unsupported.clamp_for_kiu_program(kiu_common::KIU_EUR_PROGRAM_ID),
                Language::English
            );
            assert_eq!(
                unsupported.clamp_for_kiu_program(kiu_common::KIU_USA_PROGRAM_ID),
                Language::English
            );
        }
        assert_eq!(
            Language::German.clamp_for_kiu_program(kiu_common::KIU_USA_PROGRAM_ID),
            Language::English
        );
        assert_eq!(
            Language::English.clamp_for_kiu_program(kiu_common::KIU_JPN_PROGRAM_ID),
            Language::Japanese
        );
        assert_eq!(
            Language::Japanese.clamp_for_kiu_program(kiu_common::KIU_JPN_PROGRAM_ID),
            Language::Japanese
        );
        assert_eq!(
            Language::kiu_supported_for_program(Some(kiu_common::KIU_USA_PROGRAM_ID)),
            &Language::KIU_USA
        );
        assert_eq!(
            Language::kiu_supported_for_program(Some(kiu_common::KIU_EUR_PROGRAM_ID)),
            &Language::KIU_EUR
        );
        assert_eq!(
            Language::kiu_supported_for_program(Some(kiu_common::KIU_JPN_PROGRAM_ID)),
            &Language::KIU_JPN
        );
        assert_eq!(Language::kiu_supported_for_program(None), &Language::KIU_EUR);
    }

    #[test]
    fn hud_settings_per_element_scales_air_ground_profiles_and_v033_compat() {
        // Legacy v0.3.3 [hud] TOML with no per-element scales and no [hud.air] table deserializes cleanly.
        let legacy_toml = r#"
[hud]
preset = "custom"
show_portraits = true
show_counters = false
show_powers = true
show_buffs = true
show_item_cards = true
show_health = true
show_score = false
power_label = "above_bar"
portrait_scale = 1.15
hud_scale = 0.90
hud_opacity = 0.80
counters_anchor = "top_right"
powers_anchor = "custom"
powers_pos = [22.0, 140.0]
"#;
        let legacy = Settings::from_toml_str(legacy_toml).unwrap();
        assert!(!legacy.hud.show_counters);
        assert!(!legacy.hud.show_score);
        assert_eq!(legacy.hud.power_label, HudPowerLabel::AboveBar);
        assert!((legacy.hud.portrait_scale - 1.15).abs() < 1e-6);
        assert!((legacy.hud.hud_scale - 0.90).abs() < 1e-6);
        assert_eq!(legacy.hud.powers_anchor, HudCorner::Custom);
        assert_eq!(legacy.hud.powers_pos, [22.0, 140.0]);
        // New per-element scales default to 1.0
        assert_eq!(legacy.hud.health_scale, 1.0);
        assert_eq!(legacy.hud.score_scale, 1.0);
        assert_eq!(legacy.hud.counters_scale, 1.0);
        assert_eq!(legacy.hud.powers_scale, 1.0);
        assert_eq!(legacy.hud.buffs_scale, 1.0);
        assert_eq!(legacy.hud.item_card_scale, 1.0);
        // Air profile initializes to canonical defaults
        assert_eq!(legacy.hud.air, AirHudSettings::default());

        // Independent Air vs Ground profiles produce distinct zakuro_gpu::HudConfig values.
        let mut hud = HudSettings::default();
        hud.health_scale = 1.35;
        hud.powers_scale = 0.80;
        hud.item_card_scale = 1.25;
        hud.show_buffs = true;
        hud.show_item_cards = true;
        hud.preset = hud.detect_preset();
        assert_eq!(hud.preset, HudPreset::Custom, "non-1.0 per-element scale must yield Custom preset");

        hud.air.show_counters = false;
        hud.air.health_scale = 0.75;
        hud.air.score_scale = 1.45;
        hud.air.powers_scale = 1.30;
        hud.air.powers_anchor = HudCorner::BottomLeft;
        hud.air.hud_opacity = 0.70;
        hud.air.preset = hud.air.detect_preset();
        assert_eq!(hud.air.preset, HudPreset::Custom);

        let ground_gpu = hud.to_gpu_config(HudCombatMode::Ground);
        let air_gpu = hud.to_gpu_config(HudCombatMode::Air);
        assert_ne!(ground_gpu, air_gpu);
        assert!((ground_gpu.health_scale - 1.35).abs() < 1e-6);
        assert!((ground_gpu.powers_scale - 0.80).abs() < 1e-6);
        assert!((ground_gpu.item_card_scale - 1.25).abs() < 1e-6);
        assert!(ground_gpu.show_buffs && ground_gpu.show_item_cards);

        assert!((air_gpu.health_scale - 0.75).abs() < 1e-6);
        assert!((air_gpu.score_scale - 1.45).abs() < 1e-6);
        assert!((air_gpu.powers_scale - 1.30).abs() < 1e-6);
        assert!(!air_gpu.show_counters);
        assert!(!air_gpu.show_buffs && air_gpu.show_item_cards);
        assert_eq!(air_gpu.power_label, zakuro_gpu::PowerLabelMode::Off);
        assert_eq!(air_gpu.powers_anchor, zakuro_gpu::HudAnchor::BottomLeft);

        // Ground apply_preset preserves customized Air profile.
        let air_before = hud.air.clone();
        hud.apply_preset(HudPreset::Clean);
        assert_eq!(hud.preset, HudPreset::Clean);
        assert_eq!(hud.air, air_before);

        // copy_profile copies shared fields between Ground and Air in both directions.
        hud.health_scale = 1.20;
        hud.counters_anchor = HudCorner::TopRight;
        hud.copy_profile(HudCombatMode::Ground, HudCombatMode::Air);
        assert!((hud.air.health_scale - 1.20).abs() < 1e-6);
        assert_eq!(hud.air.counters_anchor, HudCorner::TopRight);
        assert_eq!(hud.air.show_counters, hud.show_counters);

        hud.air.score_scale = 0.70;
        hud.air.powers_scale = 1.50;
        hud.show_buffs = true;
        hud.buffs_scale = 1.40;
        hud.copy_profile(HudCombatMode::Air, HudCombatMode::Ground);
        assert!((hud.score_scale - 0.70).abs() < 1e-6);
        assert!((hud.powers_scale - 1.50).abs() < 1e-6);
        // Ground-only settings remain untouched when copying from Air -> Ground.
        assert!(hud.show_buffs);
        assert!((hud.buffs_scale - 1.40).abs() < 1e-6);

        // Full TOML roundtrip preserves both Ground & Air profiles + per-element scales.
        let s = Settings { hud: hud.clone(), ..Settings::default() };
        let saved = toml::to_string_pretty(&s).unwrap();
        let loaded = Settings::from_toml_str(&saved).unwrap();
        assert_eq!(loaded.hud, hud);
    }

    /// A Ground layout no preset matches, made the way the HUD tab makes one.
    fn edited_ground_hud(hud: &mut HudSettings) {
        hud.show_buffs = false;
        hud.power_label = HudPowerLabel::AboveBar;
        hud.health_scale = 1.35;
        hud.subtitle_offset = [12.0, -8.0];
        hud.hud_opacity = 0.70;
        hud.counters_anchor = HudCorner::Custom;
        hud.counters_pos = [140.0, 20.0];
        hud.item_card_anchor = HudCorner::BottomLeft;
        hud.sync_preset_for(HudCombatMode::Ground);
    }

    #[test]
    fn custom_hud_layout_comes_back_after_trying_other_presets() {
        let mut hud = HudSettings::default();
        assert_eq!(hud.custom_layout, None);
        edited_ground_hud(&mut hud);
        assert_eq!(hud.preset, HudPreset::Custom);
        let custom = hud.clone();
        assert_eq!(hud.custom_layout, Some(HudCustomLayout::capture(&custom)));

        for preset in [HudPreset::Full, HudPreset::Clean, HudPreset::Minimal, HudPreset::Off] {
            hud.apply_preset_for(HudCombatMode::Ground, preset);
            assert_eq!(hud.preset, preset);
            assert_eq!(hud.detect_preset(), preset, "{preset:?} values are the preset's own");
            assert_eq!(hud.custom_layout, custom.custom_layout, "{preset:?} keeps the Custom layout");
        }
        hud.apply_preset_for(HudCombatMode::Ground, HudPreset::Custom);
        assert_eq!(hud, custom);
        // choosing Custom while on Custom changes nothing
        hud.apply_preset_for(HudCombatMode::Ground, HudPreset::Custom);
        assert_eq!(hud, custom);

        // the Air profile keeps its own Custom layout, untouched by the Ground one
        hud.air.show_counters = false;
        hud.air.powers_anchor = HudCorner::Custom;
        hud.air.powers_pos = [300.0, 200.0];
        hud.air.score_scale = 1.45;
        // per-element opacities belong to the layout too (orbs faded, counters not)
        hud.air.powers_opacity = 0.45;
        hud.air.counters_opacity = 0.8;
        hud.sync_preset_for(HudCombatMode::Air);
        let air_custom = hud.air.clone();
        assert_eq!(air_custom.preset, HudPreset::Custom);
        hud.apply_preset_for(HudCombatMode::Air, HudPreset::Minimal);
        hud.apply_preset_for(HudCombatMode::Ground, HudPreset::Clean);
        assert_eq!(hud.air.preset, HudPreset::Minimal);
        assert_eq!(hud.air.powers_opacity, 1.0, "presets show every element at full opacity");
        hud.apply_preset_for(HudCombatMode::Air, HudPreset::Custom);
        assert_eq!(hud.air, air_custom);
        assert_eq!((hud.air.powers_opacity, hud.air.counters_opacity), (0.45, 0.8));
        assert_eq!(hud.preset, HudPreset::Clean);
        hud.apply_preset_for(HudCombatMode::Ground, HudPreset::Custom);
        assert_eq!(HudSettings { air: air_custom.clone(), ..custom.clone() }, hud);

        // Reset goes back to Full and keeps both saved layouts
        hud.reset_profile(HudCombatMode::Ground);
        hud.reset_profile(HudCombatMode::Air);
        assert_eq!((hud.preset, hud.air.preset), (HudPreset::Full, HudPreset::Full));
        assert_eq!(hud.custom_layout, Some(HudCustomLayout::capture(&custom)));
        assert_eq!(hud.air.custom_layout, Some(AirHudCustomLayout::capture(&air_custom)));
        hud.apply_preset_for(HudCombatMode::Ground, HudPreset::Custom);
        hud.apply_preset_for(HudCombatMode::Air, HudPreset::Custom);
        assert_eq!(HudSettings { air: air_custom.clone(), ..custom.clone() }, hud);
    }

    #[test]
    fn custom_hud_layout_is_kept_across_restarts() {
        let mut settings = Settings::default();
        edited_ground_hud(&mut settings.hud);
        settings.hud.air.hud_scale = 0.75;
        settings.hud.sync_preset_for(HudCombatMode::Air);
        let custom = settings.hud.clone();
        settings.hud.apply_preset(HudPreset::Minimal);
        settings.hud.air.apply_preset(HudPreset::Off);

        let saved = toml::to_string_pretty(&settings).unwrap();
        assert!(saved.contains("[hud.custom_layout]") && saved.contains("[hud.air.custom_layout]"), "{saved}");
        let mut loaded = Settings::from_toml_str(&saved).unwrap();
        assert_eq!(loaded.hud, settings.hud);
        assert_eq!((loaded.hud.preset, loaded.hud.air.preset), (HudPreset::Minimal, HudPreset::Off));
        loaded.hud.apply_preset_for(HudCombatMode::Ground, HudPreset::Custom);
        loaded.hud.apply_preset_for(HudCombatMode::Air, HudPreset::Custom);
        assert_eq!(loaded.hud, custom);

        // saved while on Custom: loads the same, and stays the saved layout
        let saved = toml::to_string_pretty(&loaded).unwrap();
        assert_eq!(Settings::from_toml_str(&saved).unwrap(), loaded);
    }

    #[test]
    fn custom_hud_layout_seeds_from_older_configs() {
        // an older config on Custom: its layout stays and becomes the saved one
        let mut old = Settings::default();
        edited_ground_hud(&mut old.hud);
        old.hud.custom_layout = None;
        let text = toml::to_string_pretty(&old).unwrap();
        assert!(!text.contains("custom_layout"));
        let mut loaded = Settings::from_toml_str(&text).unwrap();
        assert_eq!(HudSettings { custom_layout: None, ..loaded.hud.clone() }, old.hud);
        assert_eq!(loaded.hud.custom_layout, Some(HudCustomLayout::capture(&old.hud)));
        // the Air profile was on Full: nothing saved for it
        assert_eq!(loaded.hud.air, AirHudSettings::default());
        // loading what it saves changes nothing more
        let resaved = toml::to_string_pretty(&loaded).unwrap();
        assert_eq!(Settings::from_toml_str(&resaved).unwrap(), loaded);
        // and the layout comes back after trying a preset
        loaded.hud.apply_preset(HudPreset::Off);
        loaded.hud.apply_preset(HudPreset::Custom);
        assert_eq!(HudSettings { custom_layout: None, ..loaded.hud }, old.hud);

        // an older config on a preset loads exactly as it did, with nothing saved
        let mut clean = Settings::default();
        clean.hud.apply_preset(HudPreset::Clean);
        let text = toml::to_string_pretty(&clean).unwrap();
        let loaded = Settings::from_toml_str(&text).unwrap();
        assert_eq!(loaded.hud, clean.hud);
        assert_eq!(loaded.hud.custom_layout, None);

        // a hand-written v0.3-style [hud] table on Custom
        let legacy = Settings::from_toml_str(
            "[hud]\npreset = \"custom\"\nshow_counters = false\nhud_scale = 1.2\n\n[hud.air]\npreset = \"clean\"\n",
        )
        .unwrap();
        assert!(!legacy.hud.show_counters);
        let layout = legacy.hud.custom_layout.expect("seeded");
        assert!(!layout.show_counters && (layout.hud_scale - 1.2).abs() < 1e-6);
        assert_eq!(legacy.hud.air.custom_layout, None);

        // a saved layout missing fields (or with unknown values) fills in the defaults
        let partial = Settings::from_toml_str(
            "[hud]\npreset = \"full\"\n\n[hud.custom_layout]\nshow_score = false\ncounters_anchor = \"middle\"\n",
        )
        .unwrap();
        let layout = partial.hud.custom_layout.expect("kept");
        assert_eq!(layout, HudCustomLayout { show_score: false, ..HudCustomLayout::default() });
        // one that cannot be read is dropped, and a profile on Custom saves its values again
        let unreadable = Settings::from_toml_str(
            "[hud]\npreset = \"custom\"\nshow_score = false\ncustom_layout = \"oops\"\n\n[hud.air]\ncustom_layout = 3\n",
        )
        .unwrap();
        assert!(!unreadable.hud.custom_layout.expect("seeded").show_score);
        assert_eq!(unreadable.hud.air.custom_layout, None);
    }

    /// Loads a real settings.toml (`ZAKURO_SETTINGS_TOML=<path>`, only read) and checks its HUD
    /// is unchanged, with a saved Custom layout only for a profile on Custom.
    #[test]
    #[ignore]
    fn a_real_config_keeps_its_hud() {
        let path = std::env::var("ZAKURO_SETTINGS_TOML").expect("set ZAKURO_SETTINGS_TOML");
        let text = std::fs::read_to_string(path).unwrap();
        let old: Settings = toml::from_str(&text).unwrap();
        let loaded = Settings::from_toml_str(&text).unwrap();
        let without_layouts = |hud: &HudSettings| {
            let mut hud = hud.clone();
            hud.custom_layout = None;
            hud.air.custom_layout = None;
            hud
        };
        assert_eq!(without_layouts(&loaded.hud), without_layouts(&old.hud));
        assert_eq!(
            loaded.hud.custom_layout.is_some(),
            loaded.hud.preset == HudPreset::Custom || old.hud.custom_layout.is_some()
        );
        assert_eq!(
            loaded.hud.air.custom_layout.is_some(),
            loaded.hud.air.preset == HudPreset::Custom || old.hud.air.custom_layout.is_some()
        );
        let mut back = loaded.clone();
        back.hud.apply_preset(HudPreset::Full);
        back.hud.apply_preset(HudPreset::Custom);
        if loaded.hud.preset == HudPreset::Custom {
            assert_eq!(back.hud, loaded.hud);
        }
        eprintln!(
            "ground: {:?} (layout saved: {}), air: {:?} (layout saved: {})",
            loaded.hud.preset,
            loaded.hud.custom_layout.is_some(),
            loaded.hud.air.preset,
            loaded.hud.air.custom_layout.is_some()
        );
    }

    #[test]
    fn only_edits_replacing_a_saved_custom_layout_on_a_preset_are_asked_about() {
        let edit = |hud: &HudSettings, change: fn(&mut HudSettings)| {
            let mut after = hud.clone();
            change(&mut after);
            after.sync_preset_for(HudCombatMode::Ground);
            after.sync_preset_for(HudCombatMode::Air);
            after.replaced_custom_layouts(hud)
        };
        let score_off: fn(&mut HudSettings) = |h| h.show_score = false;

        // no saved layout: edits on a preset go through silently
        let fresh = HudSettings::default();
        assert!(edit(&fresh, score_off).is_empty());

        // a saved layout and a built-in preset: the edit would replace it
        let mut hud = HudSettings::default();
        edited_ground_hud(&mut hud);
        hud.apply_preset(HudPreset::Clean);
        assert_eq!(edit(&hud, score_off), vec![HudCombatMode::Ground]);
        // on Custom: edits just update the saved layout
        let mut custom = hud.clone();
        custom.apply_preset(HudPreset::Custom);
        assert!(edit(&custom, score_off).is_empty());

        // choosing presets, choosing Custom and Reset never ask
        for change in [
            (|h: &mut HudSettings| h.apply_preset(HudPreset::Off)) as fn(&mut HudSettings),
            |h| h.apply_preset(HudPreset::Custom),
            |h| h.reset_profile(HudCombatMode::Ground),
            |h| h.reset_profile(HudCombatMode::Air),
        ] {
            let mut after = hud.clone();
            change(&mut after);
            assert!(after.replaced_custom_layouts(&hud).is_empty());
        }

        // a copy asks about the profile copied to, Ground and Air separately
        let mut both = hud.clone();
        both.air.show_counters = false;
        both.air.sync_preset();
        both.air.apply_preset(HudPreset::Full);
        let mut copied = both.clone();
        copied.health_scale = 1.3; // a Ground layout no preset matches, being copied over
        copied.copy_profile(HudCombatMode::Ground, HudCombatMode::Air);
        assert_eq!(copied.replaced_custom_layouts(&both), vec![HudCombatMode::Air]);
        let mut copied = both.clone();
        copied.copy_profile(HudCombatMode::Air, HudCombatMode::Ground);
        assert_eq!(copied.replaced_custom_layouts(&both), vec![HudCombatMode::Ground]);
    }

    #[test]
    fn editing_a_preset_makes_the_edit_the_custom_layout() {
        let mut hud = HudSettings::default();
        edited_ground_hud(&mut hud);
        let first = hud.custom_layout;
        hud.apply_preset(HudPreset::Full);

        // an edit on a preset switches to Custom, and that layout is now the saved one
        hud.show_score = false;
        hud.sync_preset_for(HudCombatMode::Ground);
        assert_eq!(hud.preset, HudPreset::Custom);
        assert_ne!(hud.custom_layout, first);
        let expected = HudSettings { show_score: false, ..HudSettings::default() };
        assert_eq!(hud.custom_layout, Some(HudCustomLayout::capture(&expected)));

        // edits on Custom keep the saved layout up to date
        hud.score_scale = 0.8;
        hud.sync_preset_for(HudCombatMode::Ground);
        assert!((hud.custom_layout.unwrap().score_scale - 0.8).abs() < 1e-6);

        // an edit that lands on a preset's values switches to it; the last Custom layout stays
        let mut hud = HudSettings::default();
        hud.show_score = false;
        hud.sync_preset_for(HudCombatMode::Ground);
        hud.show_score = true;
        hud.sync_preset_for(HudCombatMode::Ground);
        assert_eq!(hud.preset, HudPreset::Full);
        assert!(!hud.custom_layout.unwrap().show_score);

        // copying a profile is an edit of the profile copied to
        let mut hud = HudSettings::default();
        hud.air.apply_preset(HudPreset::Custom);
        assert_eq!(hud.air.custom_layout, Some(AirHudCustomLayout::default()));
        hud.air.apply_preset(HudPreset::Full);
        hud.counters_scale = 1.4;
        hud.copy_profile(HudCombatMode::Ground, HudCombatMode::Air);
        assert_eq!(hud.air.preset, HudPreset::Custom);
        assert!((hud.air.custom_layout.unwrap().counters_scale - 1.4).abs() < 1e-6);

        // Custom chosen before any layout was saved starts from the current values
        let mut hud = HudSettings::default();
        hud.apply_preset(HudPreset::Minimal);
        let minimal = hud.clone();
        hud.apply_preset(HudPreset::Custom);
        assert_eq!(hud.preset, HudPreset::Custom);
        assert_eq!(HudSettings { preset: HudPreset::Minimal, custom_layout: None, ..hud.clone() }, minimal);
        assert_eq!(hud.custom_layout, Some(HudCustomLayout::capture(&minimal)));
    }

    #[test]
    fn hud_per_element_opacity_migrates_from_shared_opacity_and_roundtrips() {
        // A v0.4.0 config: one shared opacity per profile, no per-element opacities.
        let old_toml = r#"
[hud]
preset = "custom"
hud_opacity = 0.70
counters_scale = 1.20

[hud.air]
preset = "custom"
hud_opacity = 0.55
powers_scale = 0.90
"#;
        let old = Settings::from_toml_str(old_toml).unwrap();
        assert!((old.hud.hud_opacity - 0.70).abs() < 1e-6);
        assert!((old.hud.air.hud_opacity - 0.55).abs() < 1e-6);
        assert_eq!(
            [old.hud.counters_opacity, old.hud.powers_opacity, old.hud.buffs_opacity, old.hud.item_card_opacity],
            [1.0; 4]
        );
        assert_eq!(
            [old.hud.air.counters_opacity, old.hud.air.powers_opacity, old.hud.air.item_card_opacity],
            [1.0; 3]
        );
        // Every island still renders at exactly the old shared opacity in both profiles.
        use zakuro_gpu::hud::HudIslandKind as K;
        let ground = old.hud.to_gpu_config(HudCombatMode::Ground);
        let air = old.hud.to_gpu_config(HudCombatMode::Air);
        for kind in [K::Counters, K::Powers, K::Buffs, K::ItemCard] {
            assert!((ground.island_opacity(kind) - 0.70).abs() < 1e-6, "{kind:?}");
        }
        for kind in [K::Counters, K::Powers, K::ItemCard] {
            assert!((air.island_opacity(kind) - 0.55).abs() < 1e-6, "{kind:?}");
        }

        // Older presets are still detected unchanged.
        let mut clean = HudSettings::default();
        clean.apply_preset(HudPreset::Clean);
        clean.air.apply_preset(HudPreset::Minimal);
        let text = toml::to_string_pretty(&Settings { hud: clean.clone(), ..Settings::default() }).unwrap();
        let stripped: String = text.lines().filter(|l| !l.contains("_opacity =") || l.starts_with("hud_opacity")).collect::<Vec<_>>().join("\n");
        let reloaded = Settings::from_toml_str(&stripped).unwrap();
        assert_eq!(reloaded.hud.detect_preset(), HudPreset::Clean);
        assert_eq!(reloaded.hud.air.detect_preset(), HudPreset::Minimal);
        assert_eq!(reloaded.hud, clean);

        // Special Orbs and Counters (Intensity + Hearts) are set separately, saved and loaded back.
        let mut hud = old.hud.clone();
        hud.air.hud_opacity = 1.0;
        hud.air.powers_opacity = 1.0;
        hud.air.counters_opacity = 0.40;
        hud.counters_opacity = 0.65;
        hud.buffs_opacity = 0.50;
        hud.item_card_opacity = 0.80;
        let air = hud.to_gpu_config(HudCombatMode::Air);
        assert!((air.island_opacity(K::Powers) - 1.0).abs() < 1e-6);
        assert!((air.island_opacity(K::Counters) - 0.40).abs() < 1e-6);
        let ground = hud.to_gpu_config(HudCombatMode::Ground);
        assert!((ground.island_opacity(K::Counters) - 0.70 * 0.65).abs() < 1e-6);
        assert!((ground.island_opacity(K::Powers) - 0.70).abs() < 1e-6);
        let saved = toml::to_string_pretty(&Settings { hud: hud.clone(), ..Settings::default() }).unwrap();
        let loaded = Settings::from_toml_str(&saved).unwrap();
        assert_eq!(loaded.hud, hud);

        // A non-100% element opacity makes the profile Custom; presets reset it to 100%.
        let mut full = HudSettings::default();
        full.air.counters_opacity = 0.50;
        assert_eq!(full.air.detect_preset(), HudPreset::Custom);
        full.powers_opacity = 0.50;
        assert_eq!(full.detect_preset(), HudPreset::Custom);
        full.apply_preset(HudPreset::Full);
        full.air.apply_preset(HudPreset::Full);
        assert_eq!(full.powers_opacity, 1.0);
        assert_eq!(full.air.counters_opacity, 1.0);
        assert_eq!(full.detect_preset(), HudPreset::Full);
        assert_eq!(full.air.detect_preset(), HudPreset::Full);

        // copy_profile carries the shared element opacities across, keeping Ground-only buffs.
        let mut hud = HudSettings::default();
        hud.air.counters_opacity = 0.45;
        hud.air.powers_opacity = 0.90;
        hud.buffs_opacity = 0.35;
        hud.copy_profile(HudCombatMode::Air, HudCombatMode::Ground);
        assert!((hud.counters_opacity - 0.45).abs() < 1e-6);
        assert!((hud.powers_opacity - 0.90).abs() < 1e-6);
        assert!((hud.buffs_opacity - 0.35).abs() < 1e-6);
    }

    #[test]
    fn touch_customization_defaults_clamping_and_toml_roundtrip() {
        // Legacy settings.toml without the new touch customization fields deserializes to exact defaults.
        let legacy_toml = r#"
touch_overlay = "auto"
touch_fire_while_aiming = true
"#;
        let legacy = Settings::from_toml_str(legacy_toml).unwrap();
        assert_eq!(legacy.touch_overlay, TouchOverlayMode::Auto);
        assert!(legacy.touch_fire_while_aiming);
        assert!((legacy.touch_scale - 1.0).abs() < 1e-6);
        assert!((legacy.touch_opacity - 0.75).abs() < 1e-6);
        assert!(!legacy.touch_left_handed);
        assert!(!legacy.touch_separate_fire);
        assert!(legacy.touch_show_sprint_pill);
        assert!(!legacy.touch_show_free_cam_pill);

        // Out-of-range values are clamped to supported ergonomic bounds on load.
        let clamped_low = Settings::from_toml_str("touch_scale = 0.1\ntouch_opacity = 0.0\n").unwrap();
        assert!((clamped_low.touch_scale - Settings::TOUCH_SCALE_MIN).abs() < 1e-6);
        assert!((clamped_low.touch_opacity - Settings::TOUCH_OPACITY_MIN).abs() < 1e-6);

        let clamped_high = Settings::from_toml_str("touch_scale = 4.0\ntouch_opacity = 2.5\n").unwrap();
        assert!((clamped_high.touch_scale - Settings::TOUCH_SCALE_MAX).abs() < 1e-6);
        assert!((clamped_high.touch_opacity - Settings::TOUCH_OPACITY_MAX).abs() < 1e-6);

        // Full roundtrip preserves all custom touch ergonomics settings.
        let mut custom = Settings::default();
        custom.touch_overlay = TouchOverlayMode::AlwaysOn;
        custom.touch_fire_while_aiming = false;
        custom.touch_scale = 1.25;
        custom.touch_opacity = 0.55;
        custom.touch_left_handed = true;
        custom.touch_separate_fire = true;
        custom.touch_show_sprint_pill = false;
        custom.touch_show_free_cam_pill = true;

        let saved = toml::to_string_pretty(&custom).unwrap();
        let loaded = Settings::from_toml_str(&saved).unwrap();
        assert_eq!(loaded.touch_overlay, TouchOverlayMode::AlwaysOn);
        assert!(!loaded.touch_fire_while_aiming);
        assert!((loaded.touch_scale - 1.25).abs() < 1e-6);
        assert!((loaded.touch_opacity - 0.55).abs() < 1e-6);
        assert!(loaded.touch_left_handed);
        assert!(loaded.touch_separate_fire);
        assert!(!loaded.touch_show_sprint_pill);
        assert!(loaded.touch_show_free_cam_pill);
    }

    #[test]
    fn online_mode_defaults_and_roundtrip() {
        let def = Settings::from_toml_str("").unwrap();
        assert_eq!(def.online_mode, zakuro_core::OnlineMode::Offline);

        let fallback = Settings::from_toml_str("online_mode = \"future_mode\"\n").unwrap();
        assert_eq!(fallback.online_mode, zakuro_core::OnlineMode::Offline);

        for mode in [
            zakuro_core::OnlineMode::Offline,
            zakuro_core::OnlineMode::Pretendo,
            zakuro_core::OnlineMode::Custom,
        ] {
            let s = Settings { online_mode: mode, ..Settings::default() };
            let toml = toml::to_string_pretty(&s).unwrap();
            let loaded = Settings::from_toml_str(&toml).unwrap();
            assert_eq!(loaded.online_mode, mode);
        }
    }

    #[test]
    fn v036_bugfix_settings_defaults_and_legacy_deserialization() {
        let defaults = Settings::default();
        assert!(defaults.use_sdl_controller);
        assert!(!defaults.dsu_prefer);
        assert!(defaults.local_wireless);
        assert!(defaults.dsu_gyro);

        // Existing configs without `use_sdl_controller` adopt SDL3 by default.
        let legacy = Settings::from_toml_str("pad_gyro = true\ndsu_port = 26760\n").unwrap();
        assert!(legacy.use_sdl_controller);
        assert!(!legacy.dsu_prefer);
        assert!(legacy.local_wireless);

        let mut custom = Settings::default();
        custom.use_sdl_controller = false;
        custom.dsu_prefer = true;
        custom.local_wireless = false;
        let saved = toml::to_string_pretty(&custom).unwrap();
        let loaded = Settings::from_toml_str(&saved).unwrap();
        assert!(!loaded.use_sdl_controller);
        assert!(loaded.dsu_prefer);
        assert!(!loaded.local_wireless);
    }

    #[test]
    fn multi_key_combo_bindings_and_camera_zoom_defaults_roundtrip() {
        let defaults = Keys::default();
        assert_eq!(
            defaults.camera_zoom_in,
            KeyBind::combo([InputAtom::Mod(ModifierKey::Ctrl), InputAtom::Mouse(MouseBind::WheelUp)])
        );
        assert_eq!(
            defaults.camera_zoom_out,
            KeyBind::combo([InputAtom::Mod(ModifierKey::Ctrl), InputAtom::Mouse(MouseBind::WheelDown)])
        );
        assert!(Keys::is_optional(26) && Keys::is_optional(27));
        // Bare WheelUp is NOT matched as an exact single-key bind by default Ctrl+WheelUp.
        assert!(!defaults.binds(MouseBind::WheelUp));
        assert!(defaults.binds(defaults.camera_zoom_in));

        // Legacy settings.toml without camera_zoom_in / camera_zoom_out loads default Ctrl + Scroll.
        let legacy = Settings::from_toml_str("[keys]\na = \"KeyZ\"\n").unwrap();
        assert_eq!(legacy.keys.a, KeyBind::Key(KeyCode::KeyZ));
        assert_eq!(legacy.keys.camera_zoom_in, defaults.camera_zoom_in);
        assert_eq!(legacy.keys.camera_zoom_out, defaults.camera_zoom_out);

        // Canonical order: atom order does not affect equality or serialization.
        let qe1 = KeyBind::combo([InputAtom::Key(KeyCode::KeyQ), InputAtom::Key(KeyCode::KeyE)]);
        let qe2 = KeyBind::combo([InputAtom::Key(KeyCode::KeyE), InputAtom::Key(KeyCode::KeyQ)]);
        assert_eq!(qe1, qe2);
        let cw1 = KeyBind::combo([InputAtom::Mouse(MouseBind::WheelUp), InputAtom::Mod(ModifierKey::Ctrl)]);
        assert_eq!(cw1, defaults.camera_zoom_in);

        // Full TOML roundtrip across modifier+wheel, modifier+key, multi-key chord, and modifier+mouse.
        let mut s = Settings::default();
        s.keys.camera_zoom_in = KeyBind::combo([InputAtom::Mod(ModifierKey::Alt), InputAtom::Mouse(MouseBind::WheelUp)]);
        s.keys.camera_zoom_out = KeyBind::combo([
            InputAtom::Mod(ModifierKey::Ctrl),
            InputAtom::Mod(ModifierKey::Shift),
            InputAtom::Key(KeyCode::Minus),
        ]);
        s.keys.toggle_bottom = qe1;
        s.keys.center_camera = KeyBind::combo([InputAtom::Mod(ModifierKey::Shift), InputAtom::Mouse(MouseBind::Right)]);
        let saved = toml::to_string_pretty(&s).unwrap();
        assert!(saved.contains("camera_zoom_in = \"Alt+MouseWheelUp\""), "{saved}");
        assert!(saved.contains("camera_zoom_out = \"Ctrl+Shift+Minus\""), "{saved}");
        let loaded = Settings::from_toml_str(&saved).unwrap();
        assert_eq!(loaded.keys, s.keys);

        // Hand-edited whitespace around '+' parses cleanly.
        let spaced = Settings::from_toml_str("[keys]\ncamera_zoom_in = \"Ctrl + MouseWheelUp\"\n").unwrap();
        assert_eq!(spaced.keys.camera_zoom_in, defaults.camera_zoom_in);

        // Invalid combos are rejected cleanly.
        assert!(Settings::from_toml_str("[keys]\ncamera_zoom_in = \"MouseWheelUp+MouseWheelDown\"\n").is_err());
        assert!(Settings::from_toml_str("[keys]\ncamera_zoom_in = \"Ctrl+\"\n").is_err());
        assert!(Settings::from_toml_str("[keys]\ncamera_zoom_in = \"Ctrl+Shift+Alt+Super+KeyA\"\n").is_err());

        // Wheel combo precedence: Ctrl+WheelUp works with either Left or Right Ctrl (or ModifiersState)
        // and shadows bare WheelUp only when zoom context is active (Land Battle).
        let mut keys_overlap = Keys::default();
        keys_overlap.left = KeyBind::Mouse(MouseBind::WheelUp);
        assert!(keys_overlap.is_active_wheel(
            keys_overlap.camera_zoom_in,
            MouseBind::WheelUp,
            &[KeyCode::ControlRight],
            &[],
            ModifiersState::empty(),
            true,
        ));
        assert!(!keys_overlap.is_active_wheel(
            keys_overlap.left,
            MouseBind::WheelUp,
            &[KeyCode::ControlRight],
            &[],
            ModifiersState::empty(),
            true,
        ));
        // Outside Land Battle (include_zoom = false), bare WheelUp still activates cleanly.
        assert!(keys_overlap.is_active_wheel(
            keys_overlap.left,
            MouseBind::WheelUp,
            &[KeyCode::ControlRight],
            &[],
            ModifiersState::empty(),
            false,
        ));
    }

    #[test]
    fn achievement_popups_setting_is_backward_compatible() {
        // Legacy settings.toml without `achievement_popups` defaults cleanly to Auto.
        let legacy: Settings = toml::from_str("discord_presence = true\n").unwrap();
        assert_eq!(legacy.achievement_popups, AchievementPopupMode::Auto);

        // Unknown value falls back cleanly to Auto via `or_default`.
        let unknown: Settings = toml::from_str("achievement_popups = \"future_mode\"\n").unwrap();
        assert_eq!(unknown.achievement_popups, AchievementPopupMode::Auto);

        // Explicit modes round-trip.
        for mode in AchievementPopupMode::ALL {
            let mut s = Settings::default();
            s.achievement_popups = mode;
            let raw = toml::to_string(&s).unwrap();
            let parsed: Settings = toml::from_str(&raw).unwrap();
            assert_eq!(parsed.achievement_popups, mode);
        }
    }

    #[test]
    fn slider_3d_supports_up_to_300_percent() {
        let mut s = Settings::default();
        s.stereo = Stereo3d::Off;
        s.depth_3d = 200;
        assert_eq!(s.slider_3d(), 0.0, "slider_3d must be 0 when stereo is Off");

        s.stereo = Stereo3d::SideBySide;
        s.depth_3d = 100;
        assert!((s.slider_3d() - 1.0).abs() < 1e-6);
        s.depth_3d = 200;
        assert!((s.slider_3d() - 2.0).abs() < 1e-6);
        s.depth_3d = 300;
        assert!((s.slider_3d() - 3.0).abs() < 1e-6);
        s.depth_3d = 450;
        assert!((s.slider_3d() - 3.0).abs() < 1e-6, "slider_3d clamps at 300%");
    }

    #[test]
    fn hud_subtitle_scale_serde_compat_clamping_presets_and_gpu_config() {
        // 1. Legacy settings.toml missing subtitle fields loads cleanly with 100% scale, visible, (0, 0) offset.
        let legacy_toml = r#"
[hud]
show_portraits = true
portrait_scale = 1.10
hud_scale = 0.95

[hud.air]
show_portraits = false
hud_scale = 0.85
"#;
        let legacy = Settings::from_toml_str(legacy_toml).expect("legacy hud parses cleanly");
        assert!(legacy.hud.show_subtitles);
        assert!((legacy.hud.subtitle_scale - 1.0).abs() < 1e-6);
        assert_eq!(legacy.hud.subtitle_offset, [0.0, 0.0]);
        assert!(legacy.hud.air.show_subtitles);
        assert!((legacy.hud.air.subtitle_scale - 1.0).abs() < 1e-6);
        assert_eq!(legacy.hud.air.subtitle_offset, [0.0, 0.0]);

        // 2. Out-of-range hand-edited values clamp cleanly on load.
        let clamped_toml = r#"
[hud]
subtitle_scale = 5.0
subtitle_offset = [999.0, -999.0]

[hud.air]
subtitle_scale = 0.1
subtitle_offset = [-500.0, 400.0]
"#;
        let clamped = Settings::from_toml_str(clamped_toml).expect("clamped hud parses");
        assert_eq!(clamped.hud.subtitle_scale, HudSettings::SUBTITLE_SCALE_MAX);
        assert_eq!(
            clamped.hud.subtitle_offset,
            [HudSettings::SUBTITLE_OFFSET_X_MAX, HudSettings::SUBTITLE_OFFSET_Y_MIN]
        );
        assert_eq!(clamped.hud.air.subtitle_scale, HudSettings::SUBTITLE_SCALE_MIN);
        assert_eq!(
            clamped.hud.air.subtitle_offset,
            [HudSettings::SUBTITLE_OFFSET_X_MIN, HudSettings::SUBTITLE_OFFSET_Y_MAX]
        );

        // 3. Preset detection, copy_profile, and to_gpu_config propagate subtitle settings.
        let mut hud = HudSettings::default();
        assert_eq!(hud.detect_preset(), HudPreset::Full);
        hud.subtitle_scale = 1.35;
        assert_eq!(hud.detect_preset(), HudPreset::Custom);
        hud.subtitle_offset = [14.0, -28.0];
        let gpu_g = hud.to_gpu_config(HudCombatMode::Ground);
        assert!(gpu_g.show_subtitles);
        assert!((gpu_g.subtitle_scale - 1.35).abs() < 1e-6);
        assert_eq!(gpu_g.subtitle_offset, [14.0, -28.0]);

        hud.copy_profile(HudCombatMode::Ground, HudCombatMode::Air);
        let gpu_a = hud.to_gpu_config(HudCombatMode::Air);
        assert!((gpu_a.subtitle_scale - 1.35).abs() < 1e-6);
        assert_eq!(gpu_a.subtitle_offset, [14.0, -28.0]);

        hud.apply_preset(HudPreset::Off);
        assert!(!hud.show_subtitles);
        assert_eq!(hud.detect_preset(), HudPreset::Off);
        hud.apply_preset(HudPreset::Full);
        assert!(hud.show_subtitles);
        assert!((hud.subtitle_scale - 1.0).abs() < 1e-6);
        assert_eq!(hud.subtitle_offset, [0.0, 0.0]);
        assert_eq!(hud.detect_preset(), HudPreset::Full);
    }

    #[test]
    fn button_prompts_setting_is_backward_compatible() {
        // Legacy settings.toml without `button_prompts` defaults cleanly to Auto.
        let legacy: Settings = toml::from_str("discord_presence = true\n").unwrap();
        assert_eq!(legacy.button_prompts, ButtonPromptStyle::Auto);

        // Unknown future enum variant falls back cleanly to Auto via `or_default`.
        let unknown: Settings = toml::from_str("button_prompts = \"future_controller\"\n").unwrap();
        assert_eq!(unknown.button_prompts, ButtonPromptStyle::Auto);

        // All 6 prompt styles round-trip cleanly.
        for style in ButtonPromptStyle::ALL {
            let mut s = Settings::default();
            s.button_prompts = style;
            let raw = toml::to_string(&s).unwrap();
            let parsed: Settings = toml::from_str(&raw).unwrap();
            assert_eq!(parsed.button_prompts, style);
        }
    }

    #[test]
    fn power_label_offset_and_text_colors_roundtrip_clamp_and_detect_custom() {
        // Legacy settings without new fields default cleanly to [0, 0] and white [255, 255, 255].
        let legacy = Settings::from_toml_str("[hud]\npreset = \"full\"\n").unwrap();
        assert_eq!(legacy.hud.power_label_offset, [0.0, 0.0]);
        assert_eq!(legacy.hud.subtitle_color, [255, 255, 255]);
        assert_eq!(legacy.hud.power_label_color, [255, 255, 255]);
        assert_eq!(legacy.hud.air.subtitle_color, [255, 255, 255]);
        assert_eq!(legacy.hud.detect_preset(), HudPreset::Full);
        assert_eq!(legacy.hud.air.detect_preset(), HudPreset::Full);

        // Non-default power label offset or text color triggers Custom preset detection and
        // survives Custom layout capture/restore + TOML roundtrip.
        let mut s = Settings::default();
        s.hud.power_label_offset = [35.0, -40.0];
        s.hud.subtitle_color = [255, 224, 102];
        s.hud.power_label_color = [135, 232, 255];
        s.hud.sync_preset();
        assert_eq!(s.hud.preset, HudPreset::Custom);

        // Switch away to Minimal and back to Custom -> restores offset & colors.
        s.hud.apply_preset(HudPreset::Minimal);
        assert_eq!(s.hud.power_label_offset, [0.0, 0.0]);
        assert_eq!(s.hud.subtitle_color, [255, 255, 255]);
        assert_eq!(s.hud.power_label_color, [255, 255, 255]);
        s.hud.apply_preset(HudPreset::Custom);
        assert_eq!(s.hud.power_label_offset, [35.0, -40.0]);
        assert_eq!(s.hud.subtitle_color, [255, 224, 102]);
        assert_eq!(s.hud.power_label_color, [135, 232, 255]);

        // Copy Ground -> Air copies subtitle_color too.
        s.hud.copy_profile(HudCombatMode::Ground, HudCombatMode::Air);
        assert_eq!(s.hud.air.subtitle_color, [255, 224, 102]);
        assert_eq!(s.hud.air.detect_preset(), HudPreset::Custom);

        // GPU config receives all three values.
        let gpu_g = s.hud.to_gpu_config(HudCombatMode::Ground);
        assert_eq!(gpu_g.power_label_offset, [35.0, -40.0]);
        assert_eq!(gpu_g.subtitle_color, [255, 224, 102]);
        assert_eq!(gpu_g.power_label_color, [135, 232, 255]);
        let gpu_a = s.hud.to_gpu_config(HudCombatMode::Air);
        assert_eq!(gpu_a.subtitle_color, [255, 224, 102]);

        // Out-of-range offsets get clamped cleanly on load.
        let clamped = Settings::from_toml_str(
            "[hud]\npower_label_offset = [999.0, -999.0]\nsubtitle_color = [10, 20, 30]\npower_label_color = [40, 50, 60]\n",
        )
        .unwrap();
        assert_eq!(
            clamped.hud.power_label_offset,
            [HudSettings::POWER_LABEL_OFFSET_X_MAX, HudSettings::POWER_LABEL_OFFSET_Y_MIN]
        );
        assert_eq!(clamped.hud.subtitle_color, [10, 20, 30]);
        assert_eq!(clamped.hud.power_label_color, [40, 50, 60]);
    }

    #[test]
    fn settings_preset_export_import_scopes_and_isolation() {
        let mut src = Settings::default();
        src.nickname = "Pit".to_owned();
        src.rom_path = Some(PathBuf::from("/secret/kiu.cci"));
        src.pad_air_speed = 1.85;
        src.pad_gyro_space = GyroSpace::Global;
        src.pad.a = Button::South;
        src.keys.a = KeyBind::Key(KeyCode::KeyJ);
        src.hud.subtitle_color = [255, 224, 102];
        src.hud.power_label_color = [145, 255, 175];
        src.hud.power_label_offset = [24.0, -32.0];
        src.hud.sync_preset();
        src.reticle_scale = 1.25;
        src.show_fps = true;

        // 1. Controls-only export imports controls without disturbing UI or local paths.
        let controls_toml = src.export_preset_toml(PresetExportScope::Controls).unwrap();
        assert!(!controls_toml.contains("rom_path"));
        assert!(!controls_toml.contains("nickname"));
        let mut dst = Settings::default();
        dst.nickname = "Palutena".to_owned();
        dst.rom_path = Some(PathBuf::from("/local/game.cci"));
        dst.show_fps = false;
        dst.hud.subtitle_color = [10, 20, 30];
        let summary = dst.import_preset_str(&controls_toml).unwrap();
        assert!(summary.contains("Controls"));
        assert_eq!(dst.pad_air_speed, 1.85);
        assert_eq!(dst.pad_gyro_space, GyroSpace::Global);
        assert_eq!(dst.pad.a, Button::South);
        assert_eq!(dst.keys.a, KeyBind::Key(KeyCode::KeyJ));
        // Untouched:
        assert_eq!(dst.nickname, "Palutena");
        assert_eq!(dst.rom_path, Some(PathBuf::from("/local/game.cci")));
        assert!(!dst.show_fps);
        assert_eq!(dst.hud.subtitle_color, [10, 20, 30]);

        // 2. UI-only export imports HUD/UI without disturbing controls or local paths.
        let ui_toml = src.export_preset_toml(PresetExportScope::Ui).unwrap();
        let mut dst2 = Settings::default();
        dst2.pad_air_speed = 0.75;
        dst2.keys.a = KeyBind::Key(KeyCode::KeyZ);
        let summary2 = dst2.import_preset_str(&ui_toml).unwrap();
        assert!(summary2.contains("UI"));
        assert_eq!(dst2.hud.subtitle_color, [255, 224, 102]);
        assert_eq!(dst2.hud.power_label_color, [145, 255, 175]);
        assert_eq!(dst2.hud.power_label_offset, [24.0, -32.0]);
        assert_eq!(dst2.reticle_scale, 1.25);
        assert!(dst2.show_fps);
        // Untouched:
        assert_eq!(dst2.pad_air_speed, 0.75);
        assert_eq!(dst2.keys.a, KeyBind::Key(KeyCode::KeyZ));

        // 3. Both scope imports both and clamps extreme values.
        let both_toml = src.export_preset_toml(PresetExportScope::Both).unwrap();
        let mut dst3 = Settings::default();
        let summary3 = dst3.import_preset_str(&both_toml).unwrap();
        assert!(summary3.contains("Controls") && summary3.contains("UI"));
        assert_eq!(dst3.pad_gyro_space, GyroSpace::Global);
        assert_eq!(dst3.hud.power_label_offset, [24.0, -32.0]);

        // 4. Empty or unrelated TOML fails cleanly without mutating settings.
        let err = dst3.import_preset_str("show_fps = true\n").unwrap_err();
        assert!(err.contains("[controls]"));
        let mut clamped_dst = Settings::default();
        clamped_dst
            .import_preset_str("[controls]\npad_deadzone = 9.0\n[ui]\nreticle_scale = 99.0\n")
            .unwrap();
        assert!((clamped_dst.pad_deadzone - 0.30).abs() < 1e-6);
        assert!((clamped_dst.reticle_scale - kiu_common::RETICLE_SCALE_MAX).abs() < 1e-6);
    }

    #[test]
    fn keybind_extra_cmd_modifier_guard_blocks_overlay_combos_only_when_unrequested() {
        let plain_f2 = KeyBind::Key(KeyCode::F2);
        assert!(plain_f2.has_no_extra_cmd_modifiers(ModifiersState::empty()));
        assert!(plain_f2.has_no_extra_cmd_modifiers(ModifiersState::SHIFT));
        assert!(!plain_f2.has_no_extra_cmd_modifiers(ModifiersState::ALT));
        assert!(!plain_f2.has_no_extra_cmd_modifiers(ModifiersState::CONTROL));
        assert!(!plain_f2.has_no_extra_cmd_modifiers(ModifiersState::SUPER));

        let alt_f2 = KeyBind::combo([InputAtom::Key(KeyCode::AltLeft), InputAtom::Key(KeyCode::F2)]);
        assert!(alt_f2.has_no_extra_cmd_modifiers(ModifiersState::ALT));
        assert!(!alt_f2.has_no_extra_cmd_modifiers(ModifiersState::ALT | ModifiersState::CONTROL));
    }

    #[test]
    fn pad_camera_zoom_bindings_default_unbound_and_roundtrip() {
        let def = PadButtons::default();
        assert_eq!(def.camera_zoom_in, Button::Unknown);
        assert_eq!(def.camera_zoom_out, Button::Unknown);
        assert_eq!(def.camera_zoom_cycle, Button::Unknown);

        // Legacy TOML without camera_zoom_* fields defaults to Unknown (unbound).
        let legacy = Settings::from_toml_str("[pad]\na = \"East\"\n").unwrap();
        assert_eq!(legacy.pad.camera_zoom_in, Button::Unknown);
        assert_eq!(legacy.pad.camera_zoom_out, Button::Unknown);
        assert_eq!(legacy.pad.camera_zoom_cycle, Button::Unknown);

        let mut custom = Settings::default();
        custom.pad.camera_zoom_in = Button::DPadUp;
        custom.pad.camera_zoom_out = Button::DPadDown;
        custom.pad.camera_zoom_cycle = Button::RightThumb;
        let toml_str = toml::to_string_pretty(&custom).unwrap();
        let loaded = Settings::from_toml_str(&toml_str).unwrap();
        assert_eq!(loaded.pad.camera_zoom_in, Button::DPadUp);
        assert_eq!(loaded.pad.camera_zoom_out, Button::DPadDown);
        assert_eq!(loaded.pad.camera_zoom_cycle, Button::RightThumb);
    }
}

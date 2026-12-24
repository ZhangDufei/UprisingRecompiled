//! the library, the menu over a game and the settings, drawn with egui.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

use egui::{Align, Color32, Layout, RichText, Vec2};
use winit::keyboard::KeyCode;
use zakuro_core::services::keyboard::Request;

use crate::library::{Library, ICON_SIZE};
use crate::menu_icons::{self, MenuIcon};
use crate::recompile::{Job, Stage};
use crate::gamepad::button_name;
use crate::settings::{
    CameraSource, Filter, FpsLimit, InputAtom, KeyBind, Keys, Language, MAX_COMBO_PARTS,
    ModifierKey, MouseBind, PadButtons, Renderer, Screens, Settings, Stereo3d, TopShape,
};

/// what the user asked for.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Play(PathBuf),
    /// recompile the library's game at this index.
    Recompile(usize),
    /// download a compiler, then recompile the library's game at this
    /// index with it.
    DownloadCompiler(usize),
    /// show the mods folder of the game with this program id.
    Mods(u64),
    CancelRecompile(u64),
    ChooseFolder,
    ChooseBackground,
    /// pick the picture the cameras see.
    ChooseCameraPicture,
    /// pick a font file for the game's text.
    ChooseFont,
    /// save the game's state to the slot chosen, or load it from there.
    SaveState,
    LoadState,
    /// leave the active multiplayer room or cancel a pending connection.
    LeaveRoom,
    /// Host moderation: kick (and optionally ban for room lifetime) a member by virtual MAC.
    KickRoomMember { mac: [u8; 6], ban: bool },
    /// Host a serverless Iroh P2P room with an invite code.
    HostP2pRoom,
    /// Join an Iroh P2P room using an invite code.
    JoinP2pRoom {
        invite_code: String,
        password: String,
    },
    /// Host a LAN TCP room announced over local discovery.
    HostLanRoom,
    /// Join a discovered LAN or direct TCP room at `host:port`.
    JoinDirectRoom(String),
    /// Fetch or refresh IP-protected Public Rooms from the Cloudflare Durable Object worker.
    RefreshWsPublicRooms,
    /// Create and join a new IP-protected Public Room on the Cloudflare Durable Object worker.
    HostWsPublicRoom {
        name: String,
        description: String,
        region: crate::ws_room::RoomRegion,
        max_players: usize,
        password: String,
    },
    /// Join an existing IP-protected Public Room by ID.
    JoinWsPublicRoom {
        room_id: String,
        password: String,
    },
    /// Fetch or refresh the legacy Citra/Azahar public rooms directory.
    RefreshPublicRooms,
    /// Join a Citra/Azahar ENet UDP room at `address` (`host:port` or `host`).
    JoinCitraRoom { address: String, password: String },
    /// Send a text chat message to the active Citra/Azahar room.
    SendRoomChat(String),
    /// Copy the active invite code or room address to clipboard.
    CopyInviteCode(String),
    /// take part in the Download Play offer at this place in the list, or
    /// leave the one taken part in.
    DlpJoin(usize),
    DlpLeave,
    Rescan,
    Resume,
    Reset,
    Library,
    Fullscreen,
    /// select a Kid Icarus: Uprising ROM from the first-launch setup UI.
    SelectKiuRom,
    /// pick a different Kid Icarus: Uprising ROM from the KIU-first pause menu.
    ChangeRom,
    /// rebuild the native AOT code cache for the active Kid Icarus: Uprising ROM.
    RebuildAotCache,
    /// import one or more decrypted 3DS .SAV files into KIU's live save archive.
    ImportSaveFiles,
    /// import a decrypted 3DS save folder (Checkpoint / JKSM / Citra / Azahar).
    ImportSaveFolder,
    /// export KIU's live save files to a chosen folder.
    ExportSave,
    /// export controller and/or UI settings as a portable `.toml` preset file.
    ExportSettingsPreset(crate::settings::PresetExportScope),
    /// import a portable controller / UI `.toml` settings preset file.
    ImportSettingsPreset,
    /// open KIU's live save folder in the OS file manager.
    OpenSaveFolder,
    /// toggle Portable / Local mode on the first-run setup screen before ROM import.
    TogglePortableFirstRun(bool),
    /// open the active data folder (Portable / Local or Standard AppData) in the OS file manager.
    OpenDataFolder,
    /// compute folder sizes lazily when opening the Storage switch confirmation panel.
    PrepareStorageSwitch,
    /// execute a background storage mode migration between Standard and Portable / Local mode.
    ConfirmStorageSwitch { copy_existing: bool, cleanup_old: bool },
    /// remove a leftover Standard AppData / System folder while Portable / Local mode is active.
    CleanupLeftoverStandard,
    /// check GitHub Releases for a newer desktop build.
    CheckForUpdates,
    /// download & install the available desktop build update.
    InstallUpdate,
    /// relaunch the app to apply a freshly installed desktop update.
    RestartToUpdate,
    /// recalibrate the connected PC controller's gyro zero-drift bias.
    CalibrateGyro,
    /// copy what a report on the game wants.
    CopyReport,
    Quit,
    /// the settings changed, to save and apply.
    Settings,
    /// close the game's keyboard with this text and the button pressed.
    Keyboard(String, usize),
    /// turn the running game's cheat at this index on or off.
    Cheat(usize, bool),
    /// add a cheat, its name and its code, to the running game.
    AddCheat(String, String),
    /// read the running game's cheats from their file again.
    ReloadCheats,
    /// show the cheats folder.
    CheatsFolder,
    /// Open native file picker to import a mod/texture pack archive (.zip/.7z/.tar.gz/.ips/.bps).
    ImportModArchive,
    /// Open native folder picker to import an extracted mod or texture pack folder.
    ImportModFolder,
    /// Fetch and install a mod from a GameBanana, GitHub Releases, or direct archive URL.
    ImportModUrl(String),
    /// Install a chosen file from a multi-file remote mod (index in `ResolvedRemoteMod::files`).
    InstallRemoteModFile(usize),
    /// Cancel the active remote file selection or ongoing download/import.
    CancelModImport,
    /// Fetch or refresh the live Kid Icarus: Uprising catalog from GameBanana.
    RefreshGameBananaCatalog,
    /// Open the active game's mods folder in the OS file manager.
    OpenModsFolder,
    /// Open a specific installed mod's folder in the OS file manager.
    OpenModEntryFolder(String),
    /// Toggle an installed mod on/off (`id`, `enabled`).
    ToggleMod(String, bool),
    /// Move an installed mod's priority up (`-1`) or down (`+1`).
    MoveModPriority(String, isize),
    /// Permanently uninstall a mod from the library.
    RemoveMod(String),
    /// Migrate legacy loose `textures/` or `romfs/` files into the managed mod library.
    MigrateLooseMods,
    /// Jump straight to Settings -> Mods (e.g. from Graphics -> Texture packs).
    OpenModsTab,
    /// Pick a custom Vulkan driver `.zip` or `.so` (e.g. Turnip on Android).
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    PickCustomVulkanDriver,
    /// Revert to the Android system `libvulkan.so` driver.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    ResetCustomVulkanDriver,
    /// Share/export `zakuro.log` via Android Share Sheet (or open logs folder).
    ShareDiagnosticLog,
    /// Copy diagnostic summary + recent log tail to the system clipboard.
    CopyDiagnosticReport,
    /// Open the folder textures are dumped to, for the running game.
    OpenTextureDumpFolder,
    /// Restart now to start with the graphics backend chosen in the settings.
    RestartForBackend,
    /// Restart now to open the window on the window system chosen in the settings (Linux).
    #[cfg_attr(not(all(unix, not(target_os = "macos"), not(target_os = "android"))), allow(dead_code))]
    RestartForWindowSystem,
    /// Keep the graphics backend this launch is trying.
    KeepBackend,
    /// Go back to the graphics backend used before, restarting with it.
    RevertBackend,
    /// Check the game file against the checksums stored inside it.
    VerifyRom,
    /// Stop a running ROM check.
    CancelVerifyRom,
    /// Pick an Undub ROM, Japanese KIU ROM, or LayerFS archive to extract Japanese voices.
    ImportVoicePack,
    /// Permanently remove the extracted Japanese voice pack overlay.
    RemoveVoicePack,
    /// Delete the source Undub/JP ROM file after extraction to reclaim storage.
    DeleteVoicePackSourceRom,
    /// Keep the source ROM file and dismiss the post-import delete prompt.
    DismissVoicePackDeletePrompt,
    /// Open an external link (Discord, GitHub, RecompLauncher, etc.) in the system browser.
    OpenExternalUrl(String),
    /// Jump straight to Settings -> Mods with the GameBanana catalog opened.
    OpenModsCatalog,
    /// Preview the top-right parchment achievement unlock popup from Settings -> Achievements.
    #[cfg(not(target_os = "horizon"))]
    TestAchievementPopup,
    /// Open KIU's Together Waiting Room `PLAYERS` roster & team screen from the Pause menu.
    TogetherPracticePlayers,
}

/// Live UI state for Settings -> Mods (managed mod library, importer worker, and GameBanana browser).
#[derive(Default)]
pub struct ModsUiState {
    pub manifest: zakuro_core::mods::ModManifest,
    pub loose_textures: bool,
    pub loose_romfs: bool,
    pub active_texture_count: usize,
    pub active_romfs_summary: zakuro_core::mods::LaySummary,
    pub worker: crate::mod_manager::ModManagerWorker,
    /// Transient feedback banner shown in Settings -> Mods `(is_error, msg)`.
    pub notice: Option<(bool, String)>,
    pub catalog_open: bool,
}

/// Category tabs for the unified Kid Icarus parchment settings page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    Graphics,
    Hud,
    AudioWindow,
    Controls,
    Controller,
    Mods,
    System,
    Community,
}

impl SettingsTab {
    pub const ALL: [SettingsTab; 8] = [
        SettingsTab::Graphics,
        SettingsTab::Hud,
        SettingsTab::AudioWindow,
        SettingsTab::Controls,
        SettingsTab::Controller,
        SettingsTab::Mods,
        SettingsTab::System,
        SettingsTab::Community,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SettingsTab::Graphics => "Graphics",
            SettingsTab::Hud => "HUD",
            SettingsTab::AudioWindow => "Audio & Window",
            SettingsTab::Controls => {
                if cfg!(target_os = "android") {
                    "Touch Controls"
                } else {
                    "Keyboard & Mouse"
                }
            }
            SettingsTab::Controller => "Controller",
            SettingsTab::Mods => "Mods",
            SettingsTab::System => "System",
            SettingsTab::Community => "Community",
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&t| t == self).unwrap_or(0)
    }
}

/// Tracks keys and mouse buttons held together during interactive keyboard/mouse rebinding
/// so both single inputs (`W`, `ShiftLeft`, `Scroll Up`) and multi-key combos
/// (`Ctrl + Scroll Up`, `Shift + E`, `Q + E`, `Ctrl + Left Click`) capture cleanly.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RebindCapture {
    atoms: Vec<InputAtom>,
}

impl RebindCapture {
    pub fn clear(&mut self) {
        self.atoms.clear();
    }

    /// Records a physical key press, mouse button press, or scroll wheel notch during rebinding.
    /// Returns `Some(bind)` immediately for wheel events (combining any currently held keys/buttons)
    /// or once [`MAX_COMBO_PARTS`] distinct inputs are held simultaneously.
    pub fn on_press(&mut self, atom: InputAtom) -> Option<KeyBind> {
        if atom.is_wheel() {
            let mut combined = self.atoms.clone();
            combined.push(atom);
            self.atoms.clear();
            return Some(KeyBind::from_capture(&combined));
        }
        let dup_mod = !self.atoms.is_empty()
            && self
                .atoms
                .iter()
                .any(|&a| a.normalize_for_combo() == atom.normalize_for_combo());
        if !self.atoms.contains(&atom) && !dup_mod {
            self.atoms.push(atom);
        }
        if self.atoms.len() >= MAX_COMBO_PARTS {
            let bind = KeyBind::from_capture(&self.atoms);
            self.atoms.clear();
            return Some(bind);
        }
        None
    }

    /// Records a key or mouse button release during rebinding.
    /// Commits the captured single key or multi-key chord on the first release of a captured atom.
    pub fn on_release(&mut self, atom: InputAtom) -> Option<KeyBind> {
        if self.atoms.is_empty() || !self.atoms.contains(&atom) {
            return None;
        }
        let bind = KeyBind::from_capture(&self.atoms);
        self.atoms.clear();
        Some(bind)
    }

    /// Commits immediately with an additional input atom (used for Left Click / `Ctrl + Left Click`
    /// when clicking the active rebind button or outside the panel).
    pub fn commit_with(&mut self, atom: InputAtom) -> KeyBind {
        if !self.atoms.contains(&atom) {
            self.atoms.push(atom);
        }
        let bind = KeyBind::from_capture(&self.atoms);
        self.atoms.clear();
        bind
    }

    /// Live preview string shown inside the active rebind button while holding keys (e.g. `"Ctrl + ..."`).
    pub fn preview_label(&self) -> Option<String> {
        if self.atoms.is_empty() {
            return None;
        }
        let preview = if self.atoms.len() == 1 {
            atom_name(self.atoms[0].normalize_for_combo())
        } else {
            bind_name(KeyBind::from_capture(&self.atoms))
        };
        Some(format!("{preview} + ..."))
    }
}

#[derive(Default)]
pub struct Menus {
    /// true when running in KIU-first PC launcher mode (`uprising-recompiled`).
    pub kiu_mode: bool,
    /// Active Kid Icarus: Uprising Title ID (`0004000000030100` USA or `0004000000030200` Europe),
    /// once loaded.
    pub kiu_program_id: Option<u64>,
    /// transient status banner shown under 3DS Save Data in Settings -> System `(is_error, msg)`.
    pub save_notice: Option<(bool, String)>,
    /// transient status banner shown under Presets & Backup in HUD / Controls tabs `(is_error, msg)`.
    pub preset_notice: Option<(bool, String)>,
    /// true while a native OS file/folder picker is open in the background.
    pub dialog_open: bool,
    /// active GPU adapter name for diagnostics / Graphics status display.
    pub gpu_name: String,
    /// Vulkan loader/compatibility details (`api_version`, fallback status, custom driver).
    pub vulkan_compat: Option<zakuro_gpu::VulkanCompatInfo>,
    /// live snapshot of the desktop GitHub Releases auto-updater state.
    pub update_state: crate::updater::UpdateState,
    /// live state and inline UI controls for Portable / Local mode & storage migration.
    pub storage: crate::storage::StorageUiState,
    /// live state and worker for the per-mod manager, texture pack stacking & GameBanana importer.
    pub mods: ModsUiState,
    /// live state and worker for the toggleable Japanese Voice Pack (Undub) extractor.
    pub voice_pack: crate::voice_pack::VoicePackUiState,
    /// the System view's ROM check, running or last finished.
    pub rom_check: crate::rom_check::RomCheckUiState,
    /// live state for the built-in Achievements modal, local store, and top-right toast queue.
    #[cfg(not(target_os = "horizon"))]
    pub achievements: crate::achievements::AchievementsUiState,
    /// whether the dedicated KIU parchment Achievements modal is open.
    #[cfg(not(target_os = "horizon"))]
    pub achievements_open: bool,
    /// the menu over a running game.
    pub menu_open: bool,
    /// the cheats window, and the cheat being written in it.
    pub cheats_open: bool,
    cheat_name: String,
    cheat_code: String,
    pub settings_open: bool,
    /// Kid Icarus' own options, over the menu of the running game.
    pub options_open: bool,
    /// Full-window interactive 16:9 drag-and-drop HUD layout editor overlay.
    pub hud_editor_open: bool,
    /// In-app parchment Markdown changelog modal (opened from the Title Screen badge or System tab).
    pub changelog_open: bool,
    /// Active combat HUD profile selected in Settings -> HUD and the HUD Layout Designer.
    pub hud_combat_mode: crate::settings::HudCombatMode,
    /// An edit on a built-in HUD preset held back until the player agrees it replaces their
    /// saved Custom HUD.
    pub hud_replace_prompt: Option<crate::kiu_options::HudReplacePrompt>,
    /// Active tab in the unified parchment settings page.
    pub settings_tab: SettingsTab,
    /// Page navigation animation progress: 0.0 = Setup/Pause, 1.0 = Settings page.
    pub(crate) settings_anim: f32,
    settings_anim_time: Option<f64>,
    /// Tab switch animation progress (0.0 -> 1.0) and direction (-1.0 or +1.0).
    pub(crate) tab_anim: f32,
    pub(crate) tab_dir: f32,
    /// the binding waiting for a key, by its place in Keys::all_mut.
    pub rebinding: Option<usize>,
    /// Live chord buffer while `rebinding.is_some()` so single keys and multi-key combos capture cleanly.
    pub rebind_capture: RebindCapture,
    /// the controller binding waiting for a button, by its place in
    /// PadButtons::all_mut.
    pub rebinding_pad: Option<usize>,
    /// the KIU Controls tabs show (and rebind) the Flight bindings, not the Ground ones.
    pub bind_flight: bool,
    /// the binding waiting in `rebinding` / `rebinding_pad` is a Flight one.
    pub rebind_flight: bool,
    /// a graphics backend this launch is trying: (its name, the one to go back to, when).
    pub backend_trial: Option<(&'static str, &'static str, std::time::Instant)>,
    /// the backend this launch presents with, to tell a pending change from the running one.
    pub active_renderer: Option<crate::settings::Renderer>,
    /// Linux: the window system this launch opened on, and the session it was picked from.
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    pub window_system: Option<crate::window_system::Platform>,
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    pub window_session: crate::window_system::SessionEnv,
    /// something to tell the user, until they close it.
    pub message: Option<String>,
    /// something to tell the user for a moment, over the game, and since
    /// when.
    pub toast: Option<(String, std::time::Instant)>,
    /// the slot states are saved to and loaded from, 1 to 9.
    pub slot: u8,
    /// the multiplayer window, and the password typed in it.
    pub multiplayer_open: bool,
    /// true while connected to any multiplayer room (disables cheats and save states).
    pub in_multiplayer: bool,
    /// true while in KIU's Together Practice Range waiting room (exposes Players & Options in Pause).
    pub in_together_practice: bool,
    /// the window is fullscreen (or borderless), so the pause menu's Fullscreen button offers the way back out.
    pub fullscreen: bool,
    pub room_password: String,
    pub mp_ui: crate::kiu_multiplayer::MpUiState,
    /// the icons of the games offered for Download Play.
    pub(crate) dlp_icons: HashMap<u64, egui::TextureHandle>,
    /// a report on the game, to copy from the message it goes with, and
    /// from no other.
    pub report: Option<(String, String)>,
    /// what is being typed into the game's keyboard, and what it asked for.
    typing: Option<(Request, String)>,
    /// the library's game to recompile once the player agrees to download a
    /// compiler for it.
    pub compiler_offer: Option<usize>,
    icons: HashMap<PathBuf, egui::TextureHandle>,
    background: Background,
}

/// One connected member shown in the multiplayer room roster.
pub struct RoomMemberView {
    pub nickname: String,
    pub game: String,
    pub mac: [u8; 6],
    pub is_self: bool,
    /// Optional P2P transport path diagnostic (e.g. `"Direct · 44 ms"` or `"Relayed (US-East) · 121 ms"`).
    pub path_label: Option<String>,
    pub path_is_direct: bool,
}

/// the room the player is in, as the multiplayer window shows it.
pub struct RoomView {
    pub name: String,
    pub description: Option<String>,
    pub address: Option<String>,
    /// each member's nickname, active game, virtual MAC, and whether it is this console.
    pub members: Vec<RoomMemberView>,
    /// the port of the room this program holds open, when hosting TCP.
    pub port: Option<u16>,
    /// the Iroh P2P invite code when connected via P2P.
    pub invite_code: Option<String>,
    /// measured round-trip latency in ms.
    pub ping_ms: Option<u32>,
    /// transport badge label (`"Public Cloud"`, `"P2P Invite"`, `"LAN"`, `"Direct TCP"`, `"Azahar / Citra"`).
    pub transport: &'static str,
    /// whether both host and clients have their IP addresses hidden on this transport.
    pub ip_protected: bool,
    /// read-only P2P path label for clients (e.g. `"Direct"`, `"Relayed (US-East)"`).
    pub path_label: Option<String>,
    /// compact P2P path tag for the in-game corner badge (`"Direct"` or `"Relayed"`).
    pub path_badge: Option<&'static str>,
    pub path_is_direct: bool,
    /// optional region label (e.g. `"NA-East"`, `"EU"`, `"APAC"`) for cloud-hosted public rooms.
    pub region: Option<String>,
    /// whether this console is hosting the active room.
    pub is_host: bool,
    /// whether the active room is password-protected.
    pub has_password: bool,
    /// recent chat & status messages when connected to a Citra/Azahar room.
    pub chat_lines: Vec<String>,
    /// whether text chat input is supported by the active room transport.
    pub supports_chat: bool,
    /// Download Play, while no game runs.
    pub download_play: Option<DlpView>,
}

/// the Download Play offers in the room, and where the guest is.
pub struct DlpView {
    pub offers: Vec<OfferView>,
    /// what the guest is doing, and how far along, while it takes part.
    pub doing: Option<(String, Option<f32>)>,
}

pub struct OfferView {
    pub child: u64,
    pub title: String,
    pub host: String,
    /// RGBA, ICON_SIZE square.
    pub icon: Option<Vec<u8>>,
    pub guests: u8,
    pub most: u8,
    /// why the player can't take part, when they can't.
    pub blocked: Option<String>,
}

/// the picture behind the library, decoded away from the interface.
#[derive(Default)]
struct Background {
    /// the file shown or being read.
    path: Option<PathBuf>,
    texture: Option<egui::TextureHandle>,
    loading: Option<Receiver<Result<egui::ColorImage, String>>>,
}

/// the longest side a background is kept at, bigger ones are scaled down.
const BACKGROUND_SIDE: u32 = 2560;

impl Background {
    /// the texture for path, starting to read it when it changed, none until
    /// it is ready or when there is no picture.
    fn get(&mut self, ctx: &egui::Context, path: Option<&Path>) -> Result<Option<&egui::TextureHandle>, String> {
        if self.path.as_deref() != path {
            self.path = path.map(Path::to_owned);
            self.texture = None;
            self.loading = path.map(|path| {
                let (send, receive) = channel();
                let path = path.to_owned();
                std::thread::spawn(move || {
                    let _ = send.send(decode(&path));
                });
                receive
            });
        }
        if let Some(receive) = &self.loading {
            match receive.try_recv() {
                Ok(image) => {
                    self.loading = None;
                    self.texture = Some(ctx.load_texture("library background", image?, egui::TextureOptions::LINEAR));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ctx.request_repaint(),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.loading = None,
            }
        }
        Ok(self.texture.as_ref())
    }
}

fn decode(path: &Path) -> Result<egui::ColorImage, String> {
    let image = image::open(path).map_err(|error| format!("could not open {}, {error}", path.display()))?;
    let image = if image.width().max(image.height()) > BACKGROUND_SIDE {
        image.resize(BACKGROUND_SIDE, BACKGROUND_SIDE, image::imageops::FilterType::Triangle)
    } else {
        image
    };
    let rgba = image.to_rgba8();
    Ok(egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()))
}

/// the part of a picture that fills an area without stretching it, cutting
/// off what sticks out on either side.
fn cover(area: Vec2, picture: [usize; 2]) -> egui::Rect {
    let (width, height) = (picture[0].max(1) as f32, picture[1].max(1) as f32);
    let area_ratio = area.x / area.y.max(1.0);
    let picture_ratio = width / height;
    if area_ratio > picture_ratio {
        // wider area, the picture's top and bottom are cut
        let shown = picture_ratio / area_ratio;
        egui::Rect::from_min_max(egui::pos2(0.0, (1.0 - shown) / 2.0), egui::pos2(1.0, (1.0 + shown) / 2.0))
    } else {
        let shown = area_ratio / picture_ratio;
        egui::Rect::from_min_max(egui::pos2((1.0 - shown) / 2.0, 0.0), egui::pos2((1.0 + shown) / 2.0, 1.0))
    }
}

/// Current state of the KIU-first PC setup / AOT compilation screen.
pub enum KiuSetupStage<'a> {
    NeedsRom {
        notice: Option<&'a kiu_common::RomNotice>,
        hovered_file: bool,
    },
    Compiling {
        stage: &'a str,
        fraction: f32,
        detail: &'a str,
    },
}

pub(crate) fn setup_parchment_visuals(visuals: &mut egui::Visuals) {
    visuals.override_text_color = Some(INK);
    visuals.extreme_bg_color = Color32::WHITE;
    visuals.selection.bg_fill = RED;
    visuals.selection.stroke = egui::Stroke::new(1.0, Color32::WHITE);
    let widgets = &mut visuals.widgets;
    widgets.inactive.bg_fill = Color32::WHITE;
    widgets.inactive.weak_bg_fill = Color32::from_rgb(252, 248, 240);
    widgets.inactive.bg_stroke = egui::Stroke::new(1.2, INK);
    widgets.inactive.fg_stroke = egui::Stroke::new(1.5, INK);

    let hover_fill = Color32::from_rgb(248, 232, 190);
    widgets.hovered.bg_fill = hover_fill;
    widgets.hovered.weak_bg_fill = hover_fill;
    widgets.hovered.bg_stroke = egui::Stroke::new(1.6, RED);
    widgets.hovered.fg_stroke = egui::Stroke::new(1.6, INK);

    let active_fill = Color32::from_rgb(252, 224, 146);
    widgets.active.bg_fill = active_fill;
    widgets.active.weak_bg_fill = active_fill;
    widgets.active.bg_stroke = egui::Stroke::new(1.8, RED);
    widgets.active.fg_stroke = egui::Stroke::new(1.8, INK);

    let open_fill = Color32::from_rgb(250, 234, 192);
    widgets.open.bg_fill = open_fill;
    widgets.open.weak_bg_fill = open_fill;
    widgets.open.bg_stroke = egui::Stroke::new(1.6, RED);
    widgets.open.fg_stroke = egui::Stroke::new(1.6, INK);
}

pub(crate) fn smootherstep(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * x * (x * (x * 6.0 - 15.0) + 10.0)
}

/// how far a [`parchment_icon_button`]'s icon sits in from the button's
/// left edge, and the least room between it and the label.
const ICON_INSET: f32 = 11.0;
const ICON_GAP: f32 = 7.0;

pub(crate) fn parchment_frame(margin: i8, alpha: f32) -> egui::Frame {
    let a = alpha.clamp(0.0, 1.0);
    egui::Frame::new()
        .fill(PAPER.gamma_multiply(a))
        .stroke(egui::Stroke::new(1.5, INK.gamma_multiply(a)))
        .corner_radius(8)
        .inner_margin(egui::Margin::same(margin))
        .shadow(egui::Shadow {
            offset: [3, 4],
            blur: 0,
            spread: 0,
            color: SHADOW.gamma_multiply(a),
        })
}

pub(crate) fn parchment_button(ui: &mut egui::Ui, label: &str, size: Vec2, primary: bool) -> egui::Response {
    parchment_button_with(ui, None, label, size, primary, true)
}

/// A parchment tab button: silent when clicking the already-active tab, and plays
/// a crisp KIU menu click when switching to an inactive tab.
pub(crate) fn parchment_tab_button(ui: &mut egui::Ui, label: &str, size: Vec2, active: bool) -> egui::Response {
    let resp = parchment_button_with(ui, None, label, size, active, false);
    if ui.is_enabled() && resp.clicked() && !active {
        crate::ui_sfx::emit(ui.ctx(), crate::ui_sfx::UiSfxKind::Click);
    }
    resp
}

/// a [`parchment_button`] with a line icon in a slot at its left, in the
/// label's colour; the label stays centred on the button. a label too long
/// to clear the slot drops the icon rather than crowd it.
pub(crate) fn parchment_icon_button(ui: &mut egui::Ui, icon: MenuIcon, label: &str, size: Vec2, primary: bool) -> egui::Response {
    parchment_button_with(ui, Some(icon), label, size, primary, true)
}

fn parchment_button_with(
    ui: &mut egui::Ui,
    icon: Option<MenuIcon>,
    label: &str,
    size: Vec2,
    primary: bool,
    auto_sfx: bool,
) -> egui::Response {
    let enabled = ui.is_enabled();
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = enabled && response.hovered();
        let focused = enabled && response.has_focus();
        let active = enabled && response.is_pointer_button_down_on();
        let round = egui::CornerRadius::same(6);
        let painter = ui.painter();

        // Subtle parchment drop shadow matching the game's pill buttons; presses down on click.
        let press_y = if active { 1.5 } else { 0.0 };
        let btn_rect = rect.translate(Vec2::new(0.0, press_y));
        if enabled && !active {
            painter.rect_filled(
                rect.translate(Vec2::new(0.0, 2.5)),
                round,
                if primary { Color32::from_rgb(138, 22, 24) } else { PAPER_SHADOW },
            );
        }

        let (fill, stroke, text_color) = if !enabled {
            (
                Color32::from_rgb(218, 214, 206),
                egui::Stroke::new(1.2, Color32::from_rgb(156, 150, 142)),
                Color32::from_rgb(132, 128, 122),
            )
        } else if primary {
            let fill = if active {
                Color32::from_rgb(184, 24, 28)
            } else if focused {
                Color32::from_rgb(242, 62, 54)
            } else if hovered {
                Color32::from_rgb(236, 46, 48)
            } else {
                RED
            };
            let stroke = if focused {
                egui::Stroke::new(2.0, Color32::from_rgb(247, 201, 72))
            } else if hovered || active {
                egui::Stroke::new(2.0, ORANGE)
            } else {
                egui::Stroke::new(1.5, INK)
            };
            (fill, stroke, Color32::WHITE)
        } else {
            let fill = if active {
                Color32::from_rgb(236, 200, 120)
            } else if focused {
                Color32::from_rgb(252, 224, 146)
            } else if hovered {
                Color32::from_rgb(248, 232, 190)
            } else {
                Color32::from_rgb(252, 248, 240)
            };
            let stroke = if focused {
                egui::Stroke::new(2.0, RED)
            } else if hovered || active {
                egui::Stroke::new(1.8, RED)
            } else {
                egui::Stroke::new(1.4, INK)
            };
            (fill, stroke, INK)
        };

        painter.rect_filled(btn_rect, round, fill);
        painter.rect_stroke(btn_rect, round, stroke, egui::StrokeKind::Inside);

        let galley = painter.layout_no_wrap(
            label.to_owned(),
            egui::FontId::proportional(if primary { 14.0 } else { 13.5 }),
            text_color,
        );
        let mut text_pos = btn_rect.center() - galley.size() / 2.0;
        if let Some(icon) = icon {
            let icon_size = menu_icons::ICON_SIZE.min(btn_rect.height() - 12.0).max(0.0);
            let icon_left = btn_rect.left() + ICON_INSET;
            let label_left = text_pos.x.max(icon_left + icon_size + ICON_GAP);
            if icon_size > 0.0 && label_left + galley.size().x <= btn_rect.right() - ICON_GAP {
                text_pos.x = label_left;
                let icon_center = egui::pos2(icon_left + icon_size / 2.0, btn_rect.center().y);
                menu_icons::paint(painter, icon, icon_center, icon_size, text_color);
            }
        }
        painter.galley(text_pos, galley.clone(), text_color);
        if primary && enabled {
            // Slight ink boldness matching `heavy_title`.
            painter.galley(text_pos + Vec2::new(0.5, 0.0), galley, text_color);
        }
    }
    if enabled {
        if auto_sfx && response.clicked() {
            crate::ui_sfx::emit(ui.ctx(), crate::ui_sfx::button_sfx_kind(label, primary));
        }
        crate::pad_nav::record_settings_row(ui.ctx(), response.id);
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Draws a crisp vector warning triangle (`!` inside an amber-gold triangle with ink outline;
/// never relies on emoji fonts).
pub(crate) fn paint_warning_icon(painter: &egui::Painter, center: egui::Pos2, size: f32, alpha: f32) {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.01 {
        return;
    }
    let top = egui::pos2(center.x, center.y - size * 0.50);
    let br = egui::pos2(center.x + size * 0.52, center.y + size * 0.42);
    let bl = egui::pos2(center.x - size * 0.52, center.y + size * 0.42);
    let tri = vec![top, br, bl];

    // Subtle ink shadow so the icon pops off parchment and crimson alike.
    let shadow_off = Vec2::new(0.8, 1.2);
    let shadow_tri: Vec<egui::Pos2> = tri.iter().map(|p| *p + shadow_off).collect();
    painter.add(egui::Shape::convex_polygon(
        shadow_tri,
        SHADOW.gamma_multiply(a * 0.8),
        egui::Stroke::NONE,
    ));

    painter.add(egui::Shape::convex_polygon(
        tri,
        ORANGE.gamma_multiply(a),
        egui::Stroke::new((size * 0.095).max(1.2), INK.gamma_multiply(a)),
    ));

    // Crisp exclamation stem + dot.
    let stem_w = (size * 0.135).max(1.6);
    painter.line_segment(
        [
            egui::pos2(center.x, center.y - size * 0.18),
            egui::pos2(center.x, center.y + size * 0.09),
        ],
        egui::Stroke::new(stem_w, INK.gamma_multiply(a)),
    );
    painter.circle_filled(
        egui::pos2(center.x, center.y + size * 0.25),
        (size * 0.075).max(1.05),
        INK.gamma_multiply(a),
    );
}

const DISCORD_BADGE_PNG: &[u8] = include_bytes!("assets/discord_badge.png");

fn discord_badge_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let id = egui::Id::new("kiu_discord_badge_tex_v1");
    if let Some(tex) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(tex);
    }
    let decoded = image::load_from_memory_with_format(DISCORD_BADGE_PNG, image::ImageFormat::Png)
        .ok()?
        .to_rgba8();
    let (w, h) = decoded.dimensions();
    let color_img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], decoded.as_raw());
    let tex = ctx.load_texture("kiu_discord_badge", color_img, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    Some(tex)
}

/// High-resolution supersampled Discord Clyde medallion badge matching [`paint_warning_icon`].
pub(crate) fn paint_discord_badge(painter: &egui::Painter, center: egui::Pos2, size: f32, alpha: f32) {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.01 {
        return;
    }
    if let Some(tex) = discord_badge_texture(painter.ctx()) {
        let rect = egui::Rect::from_center_size(center, Vec2::splat(size));
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        let tint = Color32::WHITE.gamma_multiply(a);
        painter.image(tex.id(), rect, uv, tint);
    }
}

impl Menus {
    /// Whether an in-app update is available to download or ready to restart.
    pub(crate) fn has_pending_update(&self) -> bool {
        matches!(
            self.update_state,
            crate::updater::UpdateState::Available(_) | crate::updater::UpdateState::ReadyToRestart { .. }
        )
    }

    /// Whether the unified Kid Icarus parchment settings page is open (or requested).
    pub(crate) fn parchment_settings_target(&self) -> bool {
        self.options_open || (self.kiu_mode && self.settings_open)
    }

    /// Advances the page-navigation and tab-switch animations once per frame and returns
    /// the eased page progress `0.0` (setup/pause) .. `1.0` (settings page).
    pub(crate) fn step_settings_anim(&mut self, ctx: &egui::Context) -> f32 {
        const PAGE_SECS: f32 = 0.28;
        const TAB_SECS: f32 = 0.34;
        let target = if self.parchment_settings_target() { 1.0 } else { 0.0 };
        let now = ctx.input(|i| i.time);
        match self.settings_anim_time {
            None => {
                // First frame: settle directly onto the initial state so tests / initial opens don't lag.
                self.settings_anim = target;
                self.tab_anim = 1.0;
                self.settings_anim_time = Some(now);
            }
            Some(prev) => {
                let dt = (now - prev).clamp(0.0, 0.05) as f32;
                if dt > 0.0 {
                    self.settings_anim_time = Some(now);
                    if (self.settings_anim - target).abs() > 1e-4 {
                        let step = dt / PAGE_SECS;
                        if target > self.settings_anim {
                            self.settings_anim = (self.settings_anim + step).min(target);
                        } else {
                            self.settings_anim = (self.settings_anim - step).max(target);
                        }
                    } else {
                        self.settings_anim = target;
                    }
                    if self.tab_anim < 1.0 {
                        self.tab_anim = (self.tab_anim + dt / TAB_SECS).min(1.0);
                    }
                }
            }
        }
        if (self.settings_anim - target).abs() > 1e-4 || self.tab_anim < 1.0 {
            ctx.request_repaint();
        }
        smootherstep(self.settings_anim)
    }

    /// Post-processes shapes painted into `layer_id` from `start_idx` onward so each
    /// distinct visual row / card flies in individually from the bottom up in a smooth
    /// cascading wave (`progress` in `0.0..=1.0`).
    ///
    /// Shapes whose vertical spans overlap (e.g. a row's label + control, a button's
    /// shadow + fill + text, or a tall card/preview canvas) are automatically merged
    /// into a single element group so nothing tears apart mid-flight, while consecutive
    /// rows cascade upward one by one.
    pub(crate) fn stagger_fly_in_up(
        ctx: &egui::Context,
        layer_id: egui::LayerId,
        start_idx: egui::layers::ShapeIdx,
        progress: f32,
    ) {
        let t = progress.clamp(0.0, 1.0);
        if t >= 1.0 {
            return;
        }
        // Per-element stagger timing across the 0.34s tab transition:
        // each row launches ~13 ms after the one above it and glides up 28 pt over ~197 ms.
        const STAGGER_STEP: f32 = 0.038;
        const MAX_DELAY: f32 = 0.42;
        const ITEM_SPAN: f32 = 0.58;
        const FLY_DISTANCE: f32 = 28.0;
        const OVERLAP_MARGIN: f32 = 1.5;

        ctx.graphics_mut(|graphics| {
            let list = graphics.entry(layer_id);
            let end_idx = list.next_idx().0;
            if start_idx.0 >= end_idx {
                return;
            }

            // 1. Collect vertical intervals of all painted shapes in this tab pass.
            let mut spans: Vec<(f32, f32, usize, bool)> = Vec::with_capacity(end_idx - start_idx.0);
            for (rel, clipped) in list.all_entries().skip(start_idx.0).enumerate() {
                let abs_idx = start_idx.0 + rel;
                if abs_idx >= end_idx {
                    break;
                }
                if matches!(clipped.shape, egui::Shape::Noop) {
                    continue;
                }
                let rect = clipped.shape.visual_bounding_rect();
                if !rect.is_finite() || rect.height() <= 0.0 {
                    continue;
                }
                let clip = clipped.clip_rect;
                let visible = rect.max.y >= clip.min.y && rect.min.y <= clip.max.y + FLY_DISTANCE;
                spans.push((rect.min.y, rect.max.y, abs_idx, visible));
            }
            if spans.is_empty() {
                return;
            }

            // 2. Merge overlapping vertical intervals into cohesive per-row / per-card groups.
            spans.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
            let mut groups: Vec<(f32, f32, bool, Vec<usize>)> = Vec::new();
            for (min_y, max_y, idx, visible) in spans {
                if let Some(last) = groups.last_mut() {
                    if min_y < last.1 - OVERLAP_MARGIN {
                        last.1 = last.1.max(max_y);
                        last.2 |= visible;
                        last.3.push(idx);
                        continue;
                    }
                }
                groups.push((min_y, max_y, visible, vec![idx]));
            }

            // 3. Assign staggered bottom-up fly-in offsets & opacity per visible group.
            let mut visible_rank = 0usize;
            for (_, _, visible, indices) in groups {
                let rank = if visible {
                    let r = visible_rank;
                    visible_rank += 1;
                    r
                } else {
                    0
                };
                let delay = (rank as f32 * STAGGER_STEP).min(MAX_DELAY);
                let local_t = ((t - delay) / ITEM_SPAN).clamp(0.0, 1.0);
                let eased = 1.0 - (1.0 - local_t).powi(3);
                let dy = (1.0 - eased) * FLY_DISTANCE;
                let alpha = eased;

                for idx in indices {
                    list.mutate_shape(egui::layers::ShapeIdx(idx), |clipped| {
                        if alpha <= 0.005 {
                            clipped.shape = egui::Shape::Noop;
                        } else {
                            if dy > 0.01 {
                                clipped.shape.translate(egui::vec2(0.0, dy));
                            }
                            if alpha < 0.999 {
                                multiply_shape_opacity(&mut clipped.shape, alpha);
                            }
                        }
                    });
                }
            }
        });
    }

    /// Centered KIU-first setup and AOT cache builder UI (replaces generic ROM library).
    pub fn kiu_setup(&mut self, ui: &mut egui::Ui, stage: &KiuSetupStage<'_>) -> Vec<Action> {
        let mut actions = Vec::new();
        let ctx = ui.ctx().clone();
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::from_rgb(18, 16, 22)))
            .show(ui, |_ui| {});

        self.draw_toast(&ctx);
        let eased = self.step_settings_anim(&ctx);
        let setup_vis = (1.0 - eased * 2.0).clamp(0.0, 1.0);
        if setup_vis <= 0.01 {
            return actions;
        }

        let screen = ctx.content_rect();
        let margin = 16.0_f32;
        let width = (screen.width() - margin * 2.0).clamp(280.0, 560.0);
        let max_inner_height = (screen.height() - margin * 2.0 - 40.0).max(180.0);
        let slide = (screen.width() * 0.24).clamp(120.0, 300.0);
        let offset_x = -slide * eased;
        let frame = parchment_frame(20, setup_vis);

        egui::Window::new("Kid Icarus: Uprising Recompiled Setup")
            .id(egui::Id::new("kiu setup"))
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .interactable(setup_vis >= 0.95)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::new(offset_x, 0.0))
            .frame(frame)
            .min_width(width)
            .max_width(width)
            .show(&ctx, |ui| {
                ui.multiply_opacity(setup_vis);
                setup_parchment_visuals(ui.visuals_mut());
                egui::ScrollArea::vertical()
                    .max_height(max_inner_height)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        let (title_rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), egui::Sense::hover());
                        heavy_title(ui.painter(), "KID ICARUS: UPRISING", title_rect.center().x, title_rect.min.y, 1.0);
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new("Kid Icarus: Uprising Recompiled Setup").strong().size(15.0).color(INK));
                        });
                        ui.add_space(12.0);

                        match stage {
                            KiuSetupStage::NeedsRom { notice, hovered_file } => {
                                ui.label(
                                    RichText::new(
                                        "Provide a decrypted USA, European, or Japanese copy of Kid Icarus: Uprising (.3ds, .cci, .zcci, or .cia) to import and launch.",
                                    )
                                    .color(INK),
                                );
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(
                                        "Drag and drop your ROM onto this window or choose a file below. It will be copied into app data once so you don't need to keep the original file around.",
                                    )
                                    .color(Color32::from_rgb(76, 68, 62)),
                                );
                                ui.add_space(14.0);

                                if let Some(notice) = notice {
                                    egui::Frame::new()
                                        .fill(Color32::from_rgb(252, 232, 232))
                                        .stroke(egui::Stroke::new(1.5, RED))
                                        .corner_radius(6)
                                        .inner_margin(egui::Margin::same(10))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.label(RichText::new(&notice.heading).strong().size(14.0).color(RED));
                                            ui.add_space(4.0);
                                            for paragraph in &notice.paragraphs {
                                                if paragraph.is_empty() {
                                                    ui.add_space(4.0);
                                                } else {
                                                    ui.label(RichText::new(paragraph).color(INK));
                                                }
                                            }
                                        });
                                    ui.add_space(12.0);
                                }

                                if *hovered_file {
                                    egui::Frame::new()
                                        .fill(Color32::from_rgb(232, 244, 255))
                                        .stroke(egui::Stroke::new(1.5, BLUE))
                                        .corner_radius(6)
                                        .inner_margin(egui::Margin::same(8))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.vertical_centered(|ui| {
                                                ui.label(RichText::new("Drop ROM file to import and launch").strong().color(INK));
                                            });
                                        });
                                    ui.add_space(12.0);
                                }

                                let btn_width = ui.available_width().min(390.0);
                                let lead = ((ui.available_width() - btn_width) * 0.5).max(0.0);
                                ui.horizontal(|ui| {
                                    ui.add_space(lead);
                                    if parchment_button(
                                        ui,
                                        "Select Decrypted ROM (.3ds / .cci / .zcci / .cia)...",
                                        Vec2::new(btn_width, 38.0),
                                        true,
                                    )
                                    .clicked()
                                    {
                                        actions.push(Action::SelectKiuRom);
                                    }
                                });

                                ui.add_space(14.0);

                                // Portable / Local mode toggle & resolved data folder preview.
                                egui::Frame::new()
                                    .fill(PAPER_LINE)
                                    .stroke(egui::Stroke::new(1.0, PAPER_SHADOW))
                                    .corner_radius(6)
                                    .inner_margin(egui::Margin::symmetric(12, 9))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        let locked = self.storage.forced_by_cli
                                            || self.storage.mode == crate::storage::StorageMode::Custom;
                                        let mut portable_on = self.storage.mode.is_portable();
                                        let check_resp = ui
                                            .add_enabled_ui(!locked, |ui| {
                                                ui.checkbox(
                                                    &mut portable_on,
                                                    RichText::new(
                                                        "Portable / Local mode (keep game data & saves next to app)",
                                                    )
                                                    .strong()
                                                    .color(INK),
                                                )
                                            })
                                            .inner;
                                        if check_resp.changed() {
                                            actions.push(Action::TogglePortableFirstRun(portable_on));
                                        }
                                        if locked {
                                            let reason = if self.storage.mode == crate::storage::StorageMode::Custom {
                                                "Storage folder set via --data."
                                            } else {
                                                "Portable / Local mode enabled via --portable."
                                            };
                                            ui.label(
                                                RichText::new(reason)
                                                    .small()
                                                    .italics()
                                                    .color(Color32::from_rgb(84, 74, 66)),
                                            );
                                        }
                                        if let Some(dir) = &self.storage.data_dir {
                                            let full = dir.display().to_string();
                                            ui.add_space(3.0);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(format!("Data folder: {full}"))
                                                        .size(11.5)
                                                        .color(Color32::from_rgb(84, 74, 66)),
                                                )
                                                .wrap(),
                                            )
                                            .on_hover_text(full);
                                        }
                                        if let Some(err) = &self.storage.first_run_error {
                                            ui.add_space(4.0);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(err).size(11.5).strong().color(RED),
                                                )
                                                .wrap(),
                                            );
                                        }
                                    });

                                ui.add_space(16.0);
                                // Subtle parchment rule separating primary setup from bottom actions.
                                let (rule_rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 2.0), egui::Sense::hover());
                                ui.painter().line_segment(
                                    [
                                        egui::pos2(rule_rect.min.x + 12.0, rule_rect.center().y),
                                        egui::pos2(rule_rect.max.x - 12.0, rule_rect.center().y),
                                    ],
                                    egui::Stroke::new(1.0, PAPER_SHADOW),
                                );
                                ui.add_space(12.0);

                                let sub_width = 128.0_f32;
                                let gap = 14.0_f32;
                                let row_width = sub_width * 2.0 + gap;
                                let row_lead = ((ui.available_width() - row_width) * 0.5).max(0.0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 0.0;
                                    ui.add_space(row_lead);
                                    if parchment_button(ui, "Settings", Vec2::new(sub_width, 32.0), false).clicked() {
                                        self.settings_open = true;
                                    }
                                    ui.add_space(gap);
                                    if parchment_button(ui, "Quit", Vec2::new(sub_width, 32.0), false).clicked() {
                                        actions.push(Action::Quit);
                                    }
                                });
                                ui.add_space(4.0);
                            }
                            KiuSetupStage::Compiling { stage, fraction, detail } => {
                                ui.label(RichText::new(*stage).strong().size(14.0).color(INK));
                                ui.add_space(8.0);
                                ui.add(
                                    egui::ProgressBar::new(fraction.clamp(0.0, 1.0))
                                        .desired_width(ui.available_width())
                                        .show_percentage()
                                        .animate(true),
                                );
                                ui.add_space(8.0);
                                ui.label(RichText::new(*detail).color(INK));
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new(
                                        "This one-time setup compiles the native PC executable cache; future launches boot straight into the game.",
                                    )
                                    .small()
                                    .color(Color32::from_rgb(76, 68, 62)),
                                );
                                ui.add_space(4.0);
                                ctx.request_repaint();
                            }
                        }
                    });

                let edge = ui.min_rect().expand(20.0);
                let painter = ui.painter().with_clip_rect(ctx.content_rect());
                vine(&painter, edge.min + Vec2::new(7.0, 7.0), Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0), 36.0);
                vine(
                    &painter,
                    egui::pos2(edge.max.x - 7.0, edge.min.y + 7.0),
                    Vec2::new(-1.0, 0.0),
                    Vec2::new(0.0, 1.0),
                    36.0,
                );
            });

        actions
    }

    /// the library, filling the window.
    pub fn library(&mut self, ui: &mut egui::Ui, library: &Library, settings: &Settings, jobs: &[Job]) -> Vec<Action> {
        let mut actions = Vec::new();
        if library.changed {
            self.icons.clear();
        }
        egui::Panel::top("library bar").show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.heading("Zakuro");
                ui.separator();
                match &settings.games {
                    Some(folder) => ui.label(folder.display().to_string()),
                    None => ui.label(RichText::new("no games folder yet").weak()),
                };
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Settings").clicked() {
                        self.settings_open = true;
                    }
                    if ui.button("Multiplayer").clicked() {
                        self.multiplayer_open = true;
                    }
                    if ui.add_enabled(settings.games.is_some(), egui::Button::new("Refresh")).clicked() {
                        actions.push(Action::Rescan);
                    }
                    if ui.button("Choose folder…").clicked() {
                        actions.push(Action::ChooseFolder);
                    }
                });
            });
            ui.add_space(6.0);
        });
        let background = match self.background.get(ui.ctx(), settings.background.as_deref()) {
            Ok(texture) => texture.map(|texture| (texture.id(), texture.size())),
            Err(error) => {
                self.message = Some(error);
                None
            }
        };
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some((texture, size)) = background {
                let area = ui.clip_rect();
                let alpha = (settings.background_opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
                ui.painter().image(texture, area, cover(area.size(), size), Color32::from_white_alpha(alpha));
            }
            if settings.games.is_none() {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() / 3.0);
                    ui.label("Pick the folder your games are in to see them here.");
                    if ui.button("Choose folder…").clicked() {
                        actions.push(Action::ChooseFolder);
                    }
                });
                return;
            }
            if library.is_scanning() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Looking for games…");
                });
                return;
            }
            if library.games.is_empty() {
                ui.label("No .3ds, .cci, .cxi or .cia files in that folder.");
                return;
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                for (index, game) in library.games.iter().enumerate() {
                    let job = jobs.iter().find(|job| job.program_id == game.program_id);
                    // over a picture, each game gets a backing to keep it
                    // readable
                    let mut frame = egui::Frame::group(ui.style());
                    if background.is_some() {
                        frame = frame.fill(ui.visuals().panel_fill.gamma_multiply(0.85));
                    }
                    frame.show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let icon = game.icon.as_ref().map(|pixels| {
                                self.icons.entry(game.path.clone()).or_insert_with(|| {
                                    let image = egui::ColorImage::from_rgba_unmultiplied([ICON_SIZE, ICON_SIZE], pixels);
                                    ui.ctx().load_texture(game.path.display().to_string(), image, egui::TextureOptions::LINEAR)
                                })
                            });
                            match icon {
                                Some(texture) => {
                                    ui.add(egui::Image::new(&*texture).fit_to_exact_size(Vec2::splat(ICON_SIZE as f32)));
                                }
                                None => {
                                    ui.allocate_space(Vec2::splat(ICON_SIZE as f32));
                                }
                            }
                            ui.vertical(|ui| {
                                ui.label(RichText::new(&game.name).strong().size(16.0));
                                if !game.publisher.is_empty() {
                                    ui.label(&game.publisher);
                                }
                                if let Some(problem) = &game.problem {
                                    ui.label(RichText::new(problem).color(Color32::from_rgb(230, 160, 80)));
                                    return;
                                }
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(format!("{:016X}", game.program_id)).weak().monospace());
                                    if game.recompiled {
                                        ui.label(RichText::new("recompiled").color(Color32::from_rgb(110, 200, 120)));
                                    }
                                    if game.modded {
                                        ui.label(RichText::new("mods").color(Color32::from_rgb(120, 170, 230)));
                                    }
                                    if let Some(update) = &game.update {
                                        let version = zakuro_fs::version_name(update.version);
                                        ui.label(RichText::new(format!("update {version}")).color(Color32::from_rgb(220, 180, 100)));
                                    }
                                    if !game.dlc.is_empty() {
                                        ui.label(RichText::new("DLC").color(Color32::from_rgb(220, 180, 100)));
                                    }
                                });
                            });
                            if game.problem.is_some() {
                                return;
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.button(RichText::new("▶ Play").size(15.0)).clicked() {
                                    actions.push(Action::Play(game.path.clone()));
                                }
                                match job {
                                    Some(job) if !job.stage().finished() => {
                                        if ui.button("Cancel").clicked() {
                                            actions.push(Action::CancelRecompile(job.program_id));
                                        }
                                        progress(ui, job);
                                    }
                                    _ => {
                                        let label = if game.recompiled { "Recompile again" } else { "Recompile" };
                                        if ui.button(label).on_hover_text("Turn the game's code into native code with 3dsrecomp, which makes it run faster. It takes around ten minutes and needs a C compiler, gcc or clang, or Zig, which Zakuro offers to download when the computer has neither.").clicked() {
                                            actions.push(Action::Recompile(index));
                                        }
                                        if let Some(Stage::Failed(error)) = job.map(Job::stage) {
                                            ui.label(RichText::new(format!("failed, {error}")).color(Color32::LIGHT_RED));
                                        }
                                    }
                                }
                                if ui.button("Mods").on_hover_text("Open the game's mods folder. Files put in its romfs folder replace the game's, the way Luma3DS and Citra take mods, and a texture pack made for Citra or Azahar goes in its textures folder.").clicked() {
                                    actions.push(Action::Mods(game.program_id));
                                }
                            });
                        });
                    });
                }
            });
        });
        actions
    }

    /// what goes over a running game, the menu when it is open and the
    /// frame rate when asked for.
    #[allow(clippy::too_many_arguments)]
    pub fn game(
        &mut self,
        ui: &mut egui::Ui,
        name: &str,
        fps: Option<f32>,
        recompiled: bool,
        fast: bool,
        jobs: &[Job],
        slot_saved: &[Option<String>; 9],
    ) -> Vec<Action> {
        let mut actions = Vec::new();
        self.slot = self.slot.clamp(1, 9);
        let saved = slot_saved[(self.slot - 1) as usize].as_deref();
        let ctx = ui.ctx().clone();
        self.draw_toast(&ctx);
        if fast {
            self.draw_fast_forward_badge(&ctx);
        }
        if let Some(fps) = fps {
            self.draw_fps_badge(&ctx, fps);
        }
        if !self.menu_open {
            return actions;
        }

        if self.kiu_mode {
            #[cfg(not(target_os = "horizon"))]
            if self.achievements_open {
                return actions;
            }
            let eased = self.step_settings_anim(&ctx);
            let pause_vis = (1.0 - eased * 2.0).clamp(0.0, 1.0);
            if pause_vis <= 0.01 {
                return actions;
            }
            let screen = ctx.content_rect();
            let width = (screen.width() - 32.0).clamp(280.0, 390.0);
            let max_height = (screen.height() - 28.0).max(220.0);
            let slide = (screen.width() * 0.24).clamp(120.0, 300.0);
            let offset_x = -slide * eased;
            let frame = parchment_frame(18, pause_vis);

            egui::Window::new("Paused")
                .id(egui::Id::new("kiu paused"))
                .title_bar(false)
                .collapsible(false)
                .resizable(false)
                .interactable(pause_vis >= 0.95)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::new(offset_x, 0.0))
                .frame(frame)
                .min_width(width)
                .max_width(width)
                .max_height(max_height)
                .show(&ctx, |ui| {
                    ui.multiply_opacity(pause_vis);
                    setup_parchment_visuals(ui.visuals_mut());
                    let inner_w = width - 36.0;
                    ui.set_width(inner_w);

                    let (title_rect, _) = ui.allocate_exact_size(Vec2::new(inner_w, 42.0), egui::Sense::hover());
                    heavy_title(ui.painter(), "PAUSED", title_rect.center().x, title_rect.min.y, 1.0);
                    ui.vertical_centered(|ui| {
                        let base = if recompiled {
                            format!("{name} · Native AOT")
                        } else {
                            format!("{name} · Interpreter")
                        };
                        let subtitle = if cfg!(target_os = "android") {
                            format!("{base} · Android Beta")
                        } else {
                            base
                        };
                        ui.label(RichText::new(subtitle).small().color(Color32::from_rgb(84, 74, 66)));
                    });
                    ui.add_space(10.0);

                    // Leave room for the pinned PAUSED header (~66 dp), margins (~36 dp),
                    // and pinned dark footer strip (~32 dp). On desktop the scroll area
                    // auto-shrinks to content with zero scrollbar; on short phones it
                    // scrolls cleanly instead of clipping off the top/bottom.
                    let body_max_h = (max_height - 144.0).max(110.0);
                    let pause_scroll = egui::ScrollArea::vertical()
                        .id_salt("kiu_pause_scroll")
                        .max_height(body_max_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            let content_w = ui.available_width().min(inner_w);
                            ui.set_width(content_w);

                            if parchment_icon_button(ui, MenuIcon::Resume, "Resume", Vec2::new(content_w, 36.0), true).clicked() {
                                actions.push(Action::Resume);
                            }
                            ui.add_space(10.0);

                            let gap = 10.0_f32;
                            let half = ((content_w - gap) * 0.5).floor();
                            let pair = |ui: &mut egui::Ui, a: (MenuIcon, &str), b: (MenuIcon, &str)| -> (bool, bool) {
                                let mut res = (false, false);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 0.0;
                                    res.0 = parchment_icon_button(ui, a.0, a.1, Vec2::new(half, 30.0), false).clicked();
                                    ui.add_space(gap);
                                    res.1 = parchment_icon_button(ui, b.0, b.1, Vec2::new(half, 30.0), false).clicked();
                                });
                                res
                            };

                            if self.in_together_practice {
                                if parchment_icon_button(
                                    ui,
                                    MenuIcon::Team,
                                    "Players & Teams",
                                    Vec2::new(content_w, 30.0),
                                    false,
                                )
                                .on_hover_text("Opens the Together Players / Team Roster screen.")
                                .clicked()
                                {
                                    actions.push(Action::TogetherPracticePlayers);
                                }
                                ui.add_space(8.0);
                            }

                            let has_update = self.has_pending_update();
                            let (fullscreen_icon, fullscreen_label) = if self.fullscreen {
                                (MenuIcon::ExitFullscreen, "Exit Fullscreen")
                            } else {
                                (MenuIcon::Fullscreen, "Fullscreen")
                            };
                            let mut settings_clicked = false;
                            let mut fs_clicked = false;
                            let mut share_log_clicked = false;
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                let mut settings_resp = parchment_icon_button(ui, MenuIcon::Settings, "Settings", Vec2::new(half, 30.0), false);
                                if has_update {
                                    let badge_pos = egui::pos2(
                                        settings_resp.rect.right() - 12.0,
                                        settings_resp.rect.center().y,
                                    );
                                    paint_warning_icon(ui.painter(), badge_pos, 15.0, pause_vis);
                                    settings_resp = settings_resp
                                        .on_hover_text("Update available — open Settings → System to install.");
                                }
                                settings_clicked = settings_resp.clicked();
                                ui.add_space(gap);
                                if cfg!(target_os = "android") {
                                    share_log_clicked =
                                        parchment_icon_button(ui, MenuIcon::Share, "Share Log", Vec2::new(half, 30.0), false).clicked();
                                } else {
                                    fs_clicked =
                                        parchment_icon_button(ui, fullscreen_icon, fullscreen_label, Vec2::new(half, 30.0), false).clicked();
                                }
                            });
                            if settings_clicked {
                                self.settings_open = true;
                            }
                            if fs_clicked {
                                actions.push(Action::Fullscreen);
                            }
                            if share_log_clicked {
                                actions.push(Action::ShareDiagnosticLog);
                            }
                            ui.add_space(8.0);

                            // Compact parchment Save / Load State bar with 9-slot dropdown selector.
                            egui::Frame::new()
                                .fill(PAPER_LINE)
                                .stroke(egui::Stroke::new(1.0, PAPER_SHADOW))
                                .corner_radius(6)
                                .inner_margin(egui::Margin::symmetric(10, 7))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    let slot_label = |slot: u8| -> String {
                                        match slot_saved[(slot - 1) as usize].as_deref() {
                                            Some(when) => format!("Slot {slot}  ·  {when}"),
                                            None => format!("Slot {slot}  ·  Empty"),
                                        }
                                    };
                                    egui::ComboBox::from_id_salt("kiu_save_state_slot")
                                        .width(ui.available_width())
                                        .selected_text(slot_label(self.slot))
                                        .show_ui(ui, |ui| {
                                            for slot in 1..=9u8 {
                                                ui.selectable_value(&mut self.slot, slot, slot_label(slot));
                                            }
                                        });
                                    ui.add_space(6.0);
                                    let slot_half = ((ui.available_width() - 8.0) * 0.5).floor();
                                    let mp_disabled_tip = "Disabled while connected to a multiplayer room.";
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 0.0;
                                        ui.add_enabled_ui(!self.in_multiplayer, |ui| {
                                            if parchment_icon_button(ui, MenuIcon::SaveState, "Save State", Vec2::new(slot_half, 28.0), false)
                                                .on_hover_text("F5 saves to this slot while playing.")
                                                .on_disabled_hover_text(mp_disabled_tip)
                                                .clicked()
                                            {
                                                actions.push(Action::SaveState);
                                            }
                                        });
                                        ui.add_space(8.0);
                                        let load_enabled = saved.is_some() && !self.in_multiplayer;
                                        let load_disabled_tip = if self.in_multiplayer {
                                            mp_disabled_tip
                                        } else {
                                            "No save state in this slot yet."
                                        };
                                        ui.add_enabled_ui(load_enabled, |ui| {
                                            if parchment_icon_button(ui, MenuIcon::LoadState, "Load State", Vec2::new(slot_half, 28.0), false)
                                                .on_hover_text("F8 loads this slot while playing.")
                                                .on_disabled_hover_text(load_disabled_tip)
                                                .clicked()
                                            {
                                                actions.push(Action::LoadState);
                                            }
                                        });
                                    });
                                });
                            ui.add_space(8.0);

                            let mut reset_clicked = false;
                            let mut cheats_clicked = false;
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                reset_clicked = parchment_icon_button(ui, MenuIcon::Reset, "Reset Game", Vec2::new(half, 30.0), false).clicked();
                                ui.add_space(gap);
                                ui.add_enabled_ui(!self.in_multiplayer, |ui| {
                                    cheats_clicked = parchment_icon_button(ui, MenuIcon::Cheats, "Cheats", Vec2::new(half, 30.0), false)
                                        .on_disabled_hover_text("Disabled while connected to a multiplayer room.")
                                        .clicked();
                                });
                            });
                            if reset_clicked {
                                actions.push(Action::Reset);
                            }
                            if cheats_clicked && !self.in_multiplayer {
                                self.cheats_open = true;
                            }
                            ui.add_space(6.0);

                            #[cfg(not(target_os = "horizon"))]
                            {
                                let (ach_clicked, cam_clicked) = pair(ui, (MenuIcon::Achievements, "Achievements"), (MenuIcon::Camera, "Camera Image"));
                                if ach_clicked {
                                    self.achievements_open = true;
                                }
                                if cam_clicked {
                                    actions.push(Action::ChooseCameraPicture);
                                }
                                ui.add_space(6.0);
                            }

                            let mut mp_clicked = false;
                            let mut rom_clicked = false;
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                mp_clicked = parchment_icon_button(ui, MenuIcon::Multiplayer, "Multiplayer", Vec2::new(half, 30.0), false).clicked();
                                ui.add_space(gap);
                                rom_clicked = parchment_icon_button(ui, MenuIcon::ChangeRom, "Change ROM...", Vec2::new(half, 30.0), false).clicked();
                            });
                            if mp_clicked {
                                self.multiplayer_open = true;
                            }
                            if rom_clicked {
                                actions.push(Action::ChangeRom);
                            }

                            ui.add_space(10.0);
                            let (rule_rect, _) = ui.allocate_exact_size(Vec2::new(content_w, 2.0), egui::Sense::hover());
                            ui.painter().line_segment(
                                [
                                    egui::pos2(rule_rect.min.x + 6.0, rule_rect.center().y),
                                    egui::pos2(rule_rect.max.x - 6.0, rule_rect.center().y),
                                ],
                                egui::Stroke::new(1.0, PAPER_SHADOW),
                            );
                            ui.add_space(8.0);

                            let (report_clicked, quit_clicked) = pair(ui, (MenuIcon::Report, "Copy Report"), (MenuIcon::Quit, "Quit"));
                            if report_clicked {
                                actions.push(Action::CopyReport);
                            }
                            if quit_clicked {
                                actions.push(Action::Quit);
                            }
                        });
                    crate::pad_nav::record_active_scroll(
                        ui.ctx(),
                        ui.layer_id(),
                        pause_scroll.id,
                        pause_scroll.inner_rect,
                        pause_scroll.content_size,
                    );
                    ui.add_space(10.0);

                    // Dark ink footer strip matching the unified Settings page.
                    let corner = egui::CornerRadius { nw: 0, ne: 0, sw: 8, se: 8 };
                    egui::Frame::new()
                        .fill(INK.gamma_multiply(pause_vis))
                        .corner_radius(corner)
                        .inner_margin(egui::Margin::symmetric(18, 5))
                        .outer_margin(egui::Margin { left: -18, right: -18, top: 0, bottom: -18 })
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.vertical_centered(|ui| {
                                let hint = if cfg!(target_os = "android") {
                                    "Back resumes · Tap Resume to continue"
                                } else {
                                    "Esc resumes · F5 Save · F8 Load · F11 Fullscreen"
                                };
                                ui.label(RichText::new(hint).color(Color32::WHITE).small());
                            });
                        });

                    let edge = ui.min_rect().expand(18.0);
                    let painter = ui.painter().with_clip_rect(ctx.content_rect());
                    vine(&painter, edge.min + Vec2::new(7.0, 7.0), Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0), 34.0);
                    vine(
                        &painter,
                        egui::pos2(edge.max.x - 7.0, edge.min.y + 7.0),
                        Vec2::new(-1.0, 0.0),
                        Vec2::new(0.0, 1.0),
                        34.0,
                    );
                });
            return actions;
        }

        // Legacy non-KIU Zakuro pause menu.
        if self.options_open {
            return actions;
        }
        egui::Window::new("Paused")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(&ctx, |ui| {
                ui.label(RichText::new(name).strong());
                ui.label(RichText::new(if recompiled { "running its recompiled code" } else { "interpreted" }).weak());
                ui.add_space(6.0);
                let wide = |ui: &mut egui::Ui, text: &str| ui.add_sized([200.0, 28.0], egui::Button::new(text)).clicked();
                if wide(ui, "Resume") {
                    actions.push(Action::Resume);
                }
                if wide(ui, "Options") {
                    self.options_open = true;
                }
                if wide(ui, "Reset") {
                    actions.push(Action::Reset);
                }
                if wide(ui, if self.fullscreen { "Exit Fullscreen" } else { "Fullscreen" }) {
                    actions.push(Action::Fullscreen);
                }
                ui.add_space(4.0);
                let slot_label = |slot: u8| -> String {
                    match slot_saved[(slot - 1) as usize].as_deref() {
                        Some(when) => format!("Slot {slot} · {when}"),
                        None => format!("Slot {slot} · Empty"),
                    }
                };
                egui::ComboBox::from_id_salt("generic_save_state_slot")
                    .width(200.0)
                    .selected_text(slot_label(self.slot))
                    .show_ui(ui, |ui| {
                        for slot in 1..=9u8 {
                            ui.selectable_value(&mut self.slot, slot, slot_label(slot));
                        }
                    });
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!self.in_multiplayer, egui::Button::new("Save state").min_size(Vec2::new(98.0, 28.0)))
                        .on_hover_text("F5 saves to this slot while playing.")
                        .on_disabled_hover_text("Disabled while connected to a multiplayer room.")
                        .clicked()
                    {
                        actions.push(Action::SaveState);
                    }
                    if ui
                        .add_enabled(saved.is_some() && !self.in_multiplayer, egui::Button::new("Load state").min_size(Vec2::new(98.0, 28.0)))
                        .on_hover_text("F8 loads this slot while playing.")
                        .on_disabled_hover_text(if self.in_multiplayer {
                            "Disabled while connected to a multiplayer room."
                        } else {
                            "No save state in this slot yet."
                        })
                        .clicked()
                    {
                        actions.push(Action::LoadState);
                    }
                });
                ui.add_space(4.0);
                if wide(ui, "Settings") {
                    self.settings_open = true;
                }
                if ui
                    .add_enabled(!self.in_multiplayer, egui::Button::new("Cheats").min_size(Vec2::new(200.0, 28.0)))
                    .on_disabled_hover_text("Disabled while connected to a multiplayer room.")
                    .clicked()
                {
                    self.cheats_open = true;
                }
                if wide(ui, "Multiplayer") {
                    self.multiplayer_open = true;
                }
                if ui
                    .add_sized([200.0, 28.0], egui::Button::new("Show the camera a picture"))
                    .on_hover_text("Pick a picture for the console's cameras to see, a QR code's say, in place of the computer's camera.")
                    .clicked()
                {
                    actions.push(Action::ChooseCameraPicture);
                }
                if wide(ui, "Copy info for a report") {
                    actions.push(Action::CopyReport);
                }
                if wide(ui, "Back to the library") {
                    actions.push(Action::Library);
                }
                if wide(ui, "Quit") {
                    actions.push(Action::Quit);
                }
                for job in jobs {
                    ui.separator();
                    ui.label(&job.name);
                    progress(ui, job);
                }
            });
        actions
    }

    /// the cheats window over a game, when open, its cheats by name, whether
    /// each is on, and their notes.
    pub fn cheats(&mut self, ctx: &egui::Context, cheats: &[(String, bool, String, bool)]) -> Vec<Action> {
        let mut actions = Vec::new();
        if self.in_multiplayer {
            self.cheats_open = false;
            return actions;
        }
        let mut open = self.cheats_open;
        egui::Window::new("Cheats").open(&mut open).default_width(380.0).show(ctx, |ui| {
            let mut checkbox = |ui: &mut egui::Ui, index: usize, name: &str, enabled: bool, notes: &str| {
                let mut on = enabled;
                let mut response = ui.checkbox(&mut on, name);
                if !notes.is_empty() {
                    response = response.on_hover_text(notes);
                }
                if response.changed() {
                    actions.push(Action::Cheat(index, on));
                }
            };
            // Zakuro's own, tested on this build of the game
            if cheats.iter().any(|cheat| cheat.3) {
                ui.label(RichText::new("Enhancements").strong());
                for (index, (name, enabled, notes, _)) in cheats.iter().enumerate().filter(|(_, cheat)| cheat.3) {
                    checkbox(ui, index, name, *enabled, "");
                    // what it does to the game and who made it, in sight
                    // before it is turned on
                    ui.indent(index, |ui| ui.label(RichText::new(notes).weak().small()));
                }
                ui.separator();
            }
            if !cheats.iter().any(|cheat| !cheat.3) {
                ui.label(RichText::new("No cheats yet. Add one below, or put the cheat file Citra or Azahar has for this game in the cheats folder.").weak());
            }
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for (index, (name, enabled, notes, _)) in cheats.iter().enumerate().filter(|(_, cheat)| !cheat.3) {
                    checkbox(ui, index, name, *enabled, notes);
                }
            });
            ui.separator();
            ui.label("Add a cheat");
            ui.add(egui::TextEdit::singleline(&mut self.cheat_name).hint_text("Name"));
            ui.add(egui::TextEdit::multiline(&mut self.cheat_code).hint_text("00000000 00000000").desired_rows(4).font(egui::TextStyle::Monospace));
            ui.horizontal(|ui| {
                if ui.button("Add").clicked() && !self.cheat_code.trim().is_empty() {
                    actions.push(Action::AddCheat(std::mem::take(&mut self.cheat_name), std::mem::take(&mut self.cheat_code)));
                }
                if ui.button("Reload").on_hover_text("Read the cheats again from their file, after changing it.").clicked() {
                    actions.push(Action::ReloadCheats);
                }
                if ui.button("Open the cheats folder").clicked() {
                    actions.push(Action::CheatsFolder);
                }
            });
        });
        self.cheats_open = open;
        actions
    }

    /// the multiplayer window, when open: P2P Invite/Friends, LAN auto-discovery,
    /// Public Rooms roadmap, and active room details.
    pub fn multiplayer(
        &mut self,
        ctx: &egui::Context,
        settings: &mut Settings,
        room: Option<&RoomView>,
        connecting: bool,
        lan_rooms: &[crate::lan_discovery::DiscoveredLanRoom],
    ) -> Vec<Action> {
        crate::kiu_multiplayer::draw_multiplayer_modal(ctx, self, settings, room, connecting, lan_rooms)
    }

    /// the settings window, when open (non-KIU Zakuro library mode; KIU mode uses the unified parchment settings page).
    pub fn settings(&mut self, ctx: &egui::Context, settings: &mut Settings) -> Vec<Action> {
        if self.kiu_mode {
            return Vec::new();
        }
        let mut actions = Vec::new();
        let before = settings.clone();
        let mut open = self.settings_open;
        // taller than a screen has room for, so it scrolls, and it can be
        // dragged to any size that fits
        let room = ctx.content_rect().height() - 16.0;
        egui::Window::new("Settings")
            .id(egui::Id::new("settings"))
            .open(&mut open)
            .vscroll(true)
            .default_size([460.0, room])
            .max_height(room)
            .show(ctx, |ui| {
                if self.kiu_mode {
                    ui.heading("Kid Icarus: Uprising ROM");
                    ui.horizontal(|ui| {
                        match &settings.rom_path {
                            Some(path) => ui.label(path.display().to_string()),
                            None => ui.label(RichText::new("none").weak()),
                        };
                        if ui.button("Change ROM...").clicked() {
                            actions.push(Action::ChangeRom);
                        }
                    });
                } else {
                    ui.heading("Games");
                    ui.horizontal(|ui| {
                        match &settings.games {
                            Some(folder) => ui.label(folder.display().to_string()),
                            None => ui.label(RichText::new("none").weak()),
                        };
                        if ui.button("Choose…").clicked() {
                            actions.push(Action::ChooseFolder);
                        }
                    });
                }

                ui.separator();
                ui.heading("Graphics");
                let previous_renderer = settings.renderer;
                egui::ComboBox::from_label("Presented with")
                    .selected_text(settings.renderer.display_name())
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut settings.renderer, Renderer::Vulkan, Renderer::Vulkan.display_name());
                        #[cfg(not(target_os = "android"))]
                        ui.selectable_value(&mut settings.renderer, Renderer::OpenGl, Renderer::OpenGl.display_name());
                    });
                if settings.renderer != previous_renderer {
                    settings.choose_renderer(previous_renderer);
                }
                if self.active_renderer.is_some_and(|active| active != settings.renderer)
                    && ui.button(format!("Restart now to use {}", settings.renderer.name())).clicked()
                {
                    actions.push(Action::RestartForBackend);
                }
                ui.checkbox(&mut settings.hardware_rasterizer, "Draw the 3D on the GPU");
                ui.add_enabled(
                    settings.hardware_rasterizer,
                    egui::Slider::new(&mut settings.resolution, 1..=zakuro_gpu::MAX_SCALE)
                        .text("Resolution")
                        .custom_formatter(|v, _| {
                            let s = v.round() as u32;
                            format!("{s}x ({}p)", s * 240)
                        }),
                )
                .on_hover_text("How many times the console's resolution the 3D is drawn at (changes live, up to 16x = 6400x3840).");
                let af_label = |v: u32| if v <= 1 { "Off".to_owned() } else { format!("{v}x") };
                ui.add_enabled_ui(settings.hardware_rasterizer && settings.renderer == Renderer::Vulkan, |ui| {
                    egui::ComboBox::from_label("Anisotropic filtering")
                        .selected_text(af_label(settings.anisotropy))
                        .show_ui(ui, |ui| {
                            for level in [1u32, 2, 4, 8, 16] {
                                ui.selectable_value(&mut settings.anisotropy, level, af_label(level));
                            }
                        });
                });
                egui::ComboBox::from_label("FPS limit")
                    .selected_text(settings.fps_limit.name())
                    .show_ui(ui, |ui| {
                        for limit in FpsLimit::ALL {
                            ui.selectable_value(&mut settings.fps_limit, limit, limit.name());
                        }
                    })
                    .response
                    .on_hover_text("Target display frame rate. Emulation stays at 1x speed; above 60 FPS, Frame interpolation renders smooth intermediate 3D frames.");
                ui.checkbox(&mut settings.vsync, "VSync")
                    .on_hover_text("Waits for the display refresh. Uncheck for minimum input lag or uncapped FPS above monitor refresh.");
                ui.add_enabled(settings.hardware_rasterizer, egui::Checkbox::new(&mut settings.texture_packs, "Texture packs"))
                    .on_hover_text("Draw a game's texture pack, made for Citra or Azahar, put in the textures folder of the game's mods folder.");
                let can_native_60 = settings.recompiled && settings.fps_limit != FpsLimit::Fps30;
                ui.add_enabled(can_native_60, egui::Checkbox::new(&mut settings.native_60fps, "Native 60 FPS"))
                    .on_hover_text("Runs Kid Icarus: Uprising's gameplay simulation natively at 60 Hz with 0 frames of interpolation latency (requires Native AOT recompiled code and an FPS limit above 30). Automatically falls back to 30 FPS in Together Mode and during 30 FPS cutscenes/movies. Pairs with Frame interpolation for 90–240/Uncapped FPS.");
                let interpolates = settings.hardware_rasterizer && settings.renderer == Renderer::Vulkan && settings.fps_limit != FpsLimit::Fps30;
                ui.horizontal_wrapped(|ui| {
                    ui.add_enabled(interpolates, egui::Checkbox::new(&mut settings.frame_interpolation, "Frame interpolation"))
                        .on_hover_text("Interpolates 3D motion between rendered frames to match your FPS limit (60, 90, 120, 144, 165, 240, or Uncapped). At 30 FPS base, adds ~1 game frame (~33 ms) of input latency; with Native 60 FPS and an FPS limit above 60, interpolates native 60 Hz frames. Requires GPU + Vulkan.");
                    if settings.native_60fps && settings.fps_limit == FpsLimit::Fps60 {
                        ui.label(
                            RichText::new("(applies to Together Mode 30→60 fallback or >60 FPS limit)")
                                .small()
                                .weak(),
                        );
                    }
                });
                ui.add(egui::Slider::new(&mut settings.scale, 1..=9).text("Window scale"));
                egui::ComboBox::from_label("Screens").selected_text(settings.layout.name()).show_ui(ui, |ui| {
                    for layout in Screens::ALL {
                        ui.selectable_value(&mut settings.layout, layout, layout.name());
                    }
                });
                egui::ComboBox::from_label("Filter").selected_text(settings.filter.name()).show_ui(ui, |ui| {
                    for filter in Filter::ALL {
                        ui.selectable_value(&mut settings.filter, filter, filter.name());
                    }
                })
                .response
                .on_hover_text("How the screens' pixels look scaled up: smooth, sharp with soft edges, or plain squares.");
                ui.checkbox(&mut settings.integer_scale, "Scale by whole numbers only")
                    .on_hover_text("Every pixel gets the same size, with a border around the screens.");
                egui::ComboBox::from_label("Top screen shape").selected_text(settings.top_shape.name()).show_ui(ui, |ui| {
                    for shape in TopShape::ALL {
                        ui.selectable_value(&mut settings.top_shape, shape, shape.name());
                    }
                })
                .response
                .on_hover_text("Shows the top screen wider than the console's. Games still draw it at the console's shape, so only turn this on with a widescreen code for the game, which draws a wider scene to match.");
                egui::ComboBox::from_label("3D").selected_text(settings.stereo.name()).show_ui(ui, |ui| {
                    for stereo in Stereo3d::ALL {
                        ui.selectable_value(&mut settings.stereo, stereo, stereo.name());
                    }
                })
                .response
                .on_hover_text("The top screen in 3D, for games that draw it: red and cyan for glasses of those colors, side by side for 3D TVs and headsets, alternate rows for passive 3D monitors. Off, games draw flat, as with the console's 3D slider down.");
                let stereo = settings.stereo != Stereo3d::Off;
                ui.add_enabled(stereo, egui::Slider::new(&mut settings.depth_3d, 0..=300).text("Depth").suffix("%"))
                    .on_hover_text("The console's 3D slider, how deep games draw the 3D (100% is the original 3DS maximum; values above 100% boost stereo separation further).");
                ui.add_enabled(stereo, egui::Checkbox::new(&mut settings.swap_eyes, "Swap eyes"))
                    .on_hover_text("Each eye gets the other's picture, for viewing cross-eyed, glasses worn the other way round, or a monitor whose rows start with the other eye.");
                #[cfg(any(debug_assertions, feature = "dev-tools"))]
                ui.label(
                    RichText::new("F9 switches them while playing, F10 between the top and the bottom screen alone.").weak(),
                );
                ui.label(RichText::new("The presenter changes the next time Zakuro starts, the 3D with the next game.").weak());

                ui.separator();
                ui.heading("Emulation");
                egui::ComboBox::from_label("Language").selected_text(settings.language.name()).show_ui(ui, |ui| {
                    for language in Language::ALL {
                        ui.selectable_value(&mut settings.language, language, language.name());
                    }
                })
                .response
                .on_hover_text("The console's system language, which titles pick their localised text and files by. It changes with the next game started, or Reset.");
                egui::ComboBox::from_label("Cameras").selected_text(settings.camera.name()).show_ui(ui, |ui| {
                    for source in CameraSource::ALL {
                        ui.selectable_value(&mut settings.camera, source, source.name());
                    }
                })
                .response
                .on_hover_text("What the console's cameras see. The computer's camera turns on only while a game takes pictures.");
                if settings.camera == CameraSource::Picture {
                    ui.horizontal(|ui| {
                        ui.label("Picture");
                        match &settings.camera_picture {
                            Some(path) => ui.label(path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()),
                            None => ui.label(RichText::new("none").weak()),
                        };
                        if ui.button("Choose…").clicked() {
                            actions.push(Action::ChooseCameraPicture);
                        }
                    });
                }
                ui.radio_value(&mut settings.recompiled, true, "Recompiled code when there is some");
                ui.radio_value(&mut settings.recompiled, false, "Interpreter only");
                ui.label(RichText::new("It changes with the next game started, or Reset.").weak());

                ui.separator();
                ui.heading("Sound");
                ui.add(egui::Slider::new(&mut settings.volume, 0.0..=1.0).text("Volume").show_value(false));
                ui.checkbox(&mut settings.mute, "Mute");

                ui.separator();
                ui.heading("Interface");
                ui.checkbox(&mut settings.show_fps, "Show the frame rate");
                if CONTROLS_HINT_ENABLED {
                    ui.checkbox(&mut settings.show_controls, "Show the controls beside the screens");
                }
                ui.horizontal(|ui| {
                    ui.label("Library background");
                    match &settings.background {
                        Some(path) => ui.label(path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()),
                        None => ui.label(RichText::new("none").weak()),
                    };
                    if ui.button("Choose…").clicked() {
                        actions.push(Action::ChooseBackground);
                    }
                    if settings.background.is_some() && ui.button("Remove").clicked() {
                        settings.background = None;
                    }
                });
                ui.add_enabled(
                    settings.background.is_some(),
                    egui::Slider::new(&mut settings.background_opacity, 0.0..=1.0)
                        .text("Opacity")
                        .custom_formatter(|value, _| format!("{:.0}%", value * 100.0)),
                );


                ui.separator();
                ui.heading("Keyboard & Mouse");
                let mut pending_lmb_rebind = None;
                egui::Grid::new("controls").num_columns(4).spacing([12.0, 4.0]).show(ui, |ui| {
                    for (i, (name, key)) in settings.keys.all_mut().into_iter().enumerate() {
                        ui.label(name);
                        let active = self.rebinding == Some(i);
                        let text = if active {
                            self.rebind_capture
                                .preview_label()
                                .unwrap_or_else(|| "press key / combo…".to_owned())
                        } else {
                            bind_name(*key)
                        };
                        if ui.add_sized([130.0, 20.0], egui::Button::new(text)).clicked() {
                            if active {
                                pending_lmb_rebind = Some(i);
                                self.rebinding = None;
                            } else {
                                self.rebinding = Some(i);
                                self.rebind_capture.clear();
                                self.rebinding_pad = None;
                                self.rebind_flight = false;
                            }
                        }
                        if i % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
                if let Some(i) = pending_lmb_rebind {
                    let bind = self.rebind_capture.commit_with(InputAtom::Mouse(MouseBind::Left));
                    settings.keys.rebind(i, bind);
                }
                if ui.button("Default controls").clicked() {
                    settings.keys = Keys::default();
                    self.rebinding = None;
                    self.rebind_capture.clear();
                }
                ui.label(RichText::new("Drag with the right mouse button to tilt the console, for games that use the motion sensors.").weak());
                ui.add(egui::Slider::new(&mut settings.air_aim_speed, 0.1..=3.0).text("Mouse aim speed, flying (2)"));
                ui.add(egui::Slider::new(&mut settings.land_aim_speed, 0.1..=5.0).text("Mouse aim speed, on foot (3)"));

                ui.separator();
                ui.heading("Controller");
                egui::Grid::new("controller").num_columns(4).spacing([12.0, 4.0]).show(ui, |ui| {
                    for (i, (name, button)) in settings.pad.all_mut().into_iter().enumerate() {
                        ui.label(name);
                        let text = if self.rebinding_pad == Some(i) { "press a button…" } else { button_name(*button) };
                        if ui.add_sized([110.0, 20.0], egui::Button::new(text)).clicked() {
                            self.rebinding_pad = Some(i);
                            self.rebind_flight = false;
                            self.rebinding = None;
                            self.rebind_capture.clear();
                        }
                        if i % 2 == 1 {
                            ui.end_row();
                        }
                    }
                });
                ui.label(RichText::new("The circle pad is the left stick, and Home opens the menu over the game.").weak());
                if ui.button("Default controller").clicked() {
                    settings.pad = PadButtons::default();
                    self.rebinding_pad = None;
                }
            });
        self.settings_open = open;
        if !open {
            self.rebinding = None;
            self.rebind_capture.clear();
            self.rebinding_pad = None;
        }
        if *settings != before {
            actions.push(Action::Settings);
        }
        actions
    }

    /// a message box, when there is something to tell.
    /// the keyboard a game opened to have text typed in, it waits until a
    /// button closes it.
    pub fn keyboard(&mut self, ctx: &egui::Context, request: &Request) -> Option<Action> {
        let fresh = self.typing.as_ref().is_none_or(|(asked, _)| asked != request);
        if fresh {
            self.typing = Some((request.clone(), request.text.clone()));
        }
        let (_, text) = self.typing.as_mut()?;
        let confirm = request.buttons.len() - 1;
        let mut action = None;
        egui::Window::new("Keyboard")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                let field = ui.add(
                    egui::TextEdit::singleline(text)
                        .hint_text(&request.hint)
                        .char_limit(request.max_length)
                        .desired_width(260.0),
                );
                if fresh {
                    field.request_focus();
                }
                let valid = request.accepts(text);
                ui.horizontal(|ui| {
                    for (button, label) in request.buttons.iter().enumerate() {
                        if ui.add_enabled(button != confirm || valid, egui::Button::new(label)).clicked() {
                            action = Some(Action::Keyboard(text.clone(), button));
                        }
                    }
                });
                // enter confirms, when the text will do; escape cancels when there is a cancel button
                if valid && field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                    action = Some(Action::Keyboard(text.clone(), confirm));
                } else if request.buttons.len() >= 2 && ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                    action = Some(Action::Keyboard(text.clone(), 0));
                }
            });
        if action.is_some() {
            self.typing = None;
        }
        action
    }

    /// asks whether to download a compiler, there being none to recompile
    /// with.
    pub fn compiler_offer(&mut self, ctx: &egui::Context) -> Option<Action> {
        let index = self.compiler_offer?;
        let size = crate::zig::download_size().map_or_else(String::new, |size| format!(", {} MB to download and around 400 MB once unpacked", size / 1_000_000));
        let mut action = None;
        egui::Window::new("Recompile")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(format!(
                    "Recompiling needs a C compiler, and Zakuro didn't find one on this computer. It can download Zig, a compiler that needs no installing, into its own folder{size}."
                ));
                ui.horizontal(|ui| {
                    if ui.button("Download it and recompile").clicked() {
                        action = Some(Action::DownloadCompiler(index));
                        self.compiler_offer = None;
                    }
                    if ui.button("Not now").clicked() {
                        self.compiler_offer = None;
                    }
                });
            });
        action
    }

    pub(crate) fn draw_toast(&mut self, ctx: &egui::Context) {
        let Some((text, since)) = self.toast.clone() else {
            return;
        };
        let is_prerelease_update = text.starts_with("Test build available");
        let is_beta_update = text.starts_with("Beta update available");
        let is_update = is_prerelease_update || is_beta_update || text.starts_with("Update available");
        let total_secs = if is_update { 10.0_f32 } else { 2.5_f32 };
        let elapsed = since.elapsed().as_secs_f32();
        if elapsed >= total_secs {
            self.toast = None;
            return;
        }
        let fade_in = (elapsed / 0.16).clamp(0.0, 1.0);
        let fade_out = ((total_secs - elapsed) / if is_update { 0.5 } else { 0.35 }).clamp(0.0, 1.0);
        let alpha = smootherstep(fade_in.min(fade_out));
        let slide_y = (1.0 - smootherstep(fade_in)) * -6.0;

        egui::Area::new(egui::Id::new("toast"))
            .anchor(egui::Align2::CENTER_TOP, Vec2::new(0.0, 10.0 + slide_y))
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ctx, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                if self.kiu_mode {
                    let frame = egui::Frame::new()
                        .fill(PAPER.gamma_multiply(0.96 * alpha))
                        .stroke(egui::Stroke::new(
                            1.5,
                            if is_update {
                                RED.gamma_multiply(alpha)
                            } else {
                                INK.gamma_multiply(alpha)
                            },
                        ))
                        .corner_radius(7)
                        .inner_margin(egui::Margin::symmetric(12, 7))
                        .shadow(egui::Shadow {
                            offset: [2, 3],
                            blur: 0,
                            spread: 0,
                            color: SHADOW.gamma_multiply(alpha),
                        });
                    frame.show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if is_update {
                                let badge_label = if is_prerelease_update {
                                    "TEST BUILD"
                                } else if is_beta_update {
                                    "BETA"
                                } else {
                                    "UPDATE"
                                };
                                egui::Frame::new()
                                    .fill(RED.gamma_multiply(alpha))
                                    .stroke(egui::Stroke::new(1.0, ORANGE.gamma_multiply(alpha)))
                                    .corner_radius(4)
                                    .inner_margin(egui::Margin::symmetric(6, 2))
                                    .show(ui, |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(badge_label)
                                                    .size(10.5)
                                                    .strong()
                                                    .color(Color32::WHITE.gamma_multiply(alpha)),
                                            )
                                            .wrap_mode(egui::TextWrapMode::Extend),
                                        );
                                    });
                                let trimmed = text
                                    .split(" — ")
                                    .next()
                                    .unwrap_or(text.as_str())
                                    .trim();
                                let body = if let Some(ver) = trimmed.strip_prefix("Update available: ") {
                                    format!("New version {ver} available")
                                } else {
                                    trimmed.to_owned()
                                };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(body)
                                            .size(13.0)
                                            .strong()
                                            .color(INK.gamma_multiply(alpha)),
                                    )
                                    .wrap_mode(egui::TextWrapMode::Extend),
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new("· Settings → System")
                                            .size(12.0)
                                            .color(Color32::from_rgb(108, 94, 82).gamma_multiply(alpha)),
                                    )
                                    .wrap_mode(egui::TextWrapMode::Extend),
                                );
                            } else {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new("◆")
                                            .size(11.0)
                                            .color(RED.gamma_multiply(alpha)),
                                    )
                                    .wrap_mode(egui::TextWrapMode::Extend),
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&text)
                                            .size(13.0)
                                            .strong()
                                            .color(INK.gamma_multiply(alpha)),
                                    )
                                    .wrap_mode(egui::TextWrapMode::Extend),
                                );
                            }
                        });
                    });
                } else {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.add(egui::Label::new(&text).wrap_mode(egui::TextWrapMode::Extend));
                    });
                }
            });
        ctx.request_repaint();
    }

    fn draw_fps_badge(&self, ctx: &egui::Context, fps: f32) {
        // Clicks go through to the screen under it; `TextWrapMode::Extend` prevents the
        // cached Area width from wrapping "fps" onto a second line when digits expand (e.g. 60 -> 120).
        egui::Area::new(egui::Id::new("fps"))
            .fixed_pos(egui::pos2(10.0, 10.0))
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ctx, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                if self.kiu_mode {
                    let frame = egui::Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(26, 20, 18, 205))
                        .stroke(egui::Stroke::new(
                            1.2,
                            Color32::from_rgba_unmultiplied(235, 175, 72, 215),
                        ))
                        .corner_radius(6)
                        .inner_margin(egui::Margin::symmetric(9, 4))
                        .shadow(egui::Shadow {
                            offset: [2, 2],
                            blur: 0,
                            spread: 0,
                            color: Color32::from_black_alpha(120),
                        });
                    frame.show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.set_min_height(18.0);
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!("{fps:.0}"))
                                        .monospace()
                                        .size(13.0)
                                        .strong()
                                        .color(PAPER),
                                )
                                .wrap_mode(egui::TextWrapMode::Extend),
                            );
                            ui.add(
                                egui::Label::new(
                                    RichText::new("FPS")
                                        .size(10.5)
                                        .strong()
                                        .color(ORANGE),
                                )
                                .wrap_mode(egui::TextWrapMode::Extend),
                            );
                        });
                    });
                } else {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(format!("{fps:.0} fps")).monospace())
                                .wrap_mode(egui::TextWrapMode::Extend),
                        );
                    });
                }
            });
    }

    fn draw_fast_forward_badge(&self, ctx: &egui::Context) {
        egui::Area::new(egui::Id::new("fast forward"))
            .anchor(egui::Align2::RIGHT_TOP, Vec2::new(-10.0, 10.0))
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ctx, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                if self.kiu_mode {
                    let frame = egui::Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(26, 20, 18, 205))
                        .stroke(egui::Stroke::new(
                            1.2,
                            Color32::from_rgba_unmultiplied(235, 175, 72, 215),
                        ))
                        .corner_radius(6)
                        .inner_margin(egui::Margin::symmetric(9, 4))
                        .shadow(egui::Shadow {
                            offset: [2, 2],
                            blur: 0,
                            spread: 0,
                            color: Color32::from_black_alpha(120),
                        });
                    frame.show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new("» FAST FORWARD")
                                    .size(11.0)
                                    .strong()
                                    .color(ORANGE),
                            )
                            .wrap_mode(egui::TextWrapMode::Extend),
                        );
                    });
                } else {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.add(
                            egui::Label::new(RichText::new("» fast forward").monospace())
                                .wrap_mode(egui::TextWrapMode::Extend),
                        );
                    });
                }
            });
    }

    /// Asks whether to keep a graphics backend this launch is trying, going back on its own
    /// when the time runs out (the player may be looking at a black screen).
    pub fn backend_confirm(&mut self, ctx: &egui::Context) -> Vec<Action> {
        let Some((trying, back_to, deadline)) = self.backend_trial else { return Vec::new() };
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            self.backend_trial = None;
            crate::pad_nav::clear_active_dialog(ctx);
            ctx.request_repaint();
            return vec![Action::RevertBackend];
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
        let escape = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let seconds = (left.as_secs_f32().ceil() as u64).clamp(1, 15);
        let is_opengl = trying.starts_with("OpenGL");
        let trying_display = if is_opengl { "OpenGL (Software)" } else { trying };
        let text = format!(
            "The game is now drawn with {trying_display}. If it looks right, keep it. \
             Otherwise this goes back to {back_to} in {seconds} s."
        );
        let opengl_warning = is_opengl.then_some(
            "Warning: OpenGL (Software) is a legacy fallback and is not performant for 3D gameplay. \
             Use Vulkan whenever your GPU supports it."
        );
        let keep_label = format!("Keep {trying}");
        let back_label = format!("Go Back to {back_to}");
        let mut action = escape.then_some(Action::RevertBackend);
        let mut any_focused = false;
        let screen = ctx.content_rect();
        let width = (screen.width() - 48.0).clamp(280.0, 460.0);
        let window = egui::Window::new("Keep graphics backend?")
            .id(egui::Id::new("backend trial"))
            .order(egui::Order::Foreground)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO);
        let window = if self.kiu_mode {
            window.title_bar(false).frame(parchment_frame(18, 1.0)).min_width(width).max_width(width)
        } else {
            window
        };
        let resp = window.show(ctx, |ui| {
            if self.kiu_mode {
                setup_parchment_visuals(ui.visuals_mut());
                let inner_w = width - 36.0;
                ui.set_width(inner_w);
                let (title_rect, _) = ui.allocate_exact_size(Vec2::new(inner_w, 34.0), egui::Sense::hover());
                heavy_title(ui.painter(), "KEEP GRAPHICS BACKEND?", title_rect.center().x, title_rect.min.y, 0.85);
                ui.add_space(6.0);
                ui.add(egui::Label::new(RichText::new(text.as_str()).color(INK)).wrap());
                if let Some(warn) = opengl_warning {
                    ui.add_space(6.0);
                    ui.add(egui::Label::new(RichText::new(warn).strong().color(Color32::from_rgb(168, 34, 34))).wrap());
                }
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    let (keep_w, back_w, gap) = (150.0, 170.0, 10.0);
                    ui.add_space(((inner_w - keep_w - back_w - gap) * 0.5).max(0.0));
                    let keep_resp = parchment_button(ui, &keep_label, Vec2::new(keep_w, 30.0), true);
                    ui.add_space(gap);
                    let back_resp = parchment_button(ui, &back_label, Vec2::new(back_w, 30.0), false);
                    any_focused = keep_resp.has_focus() || back_resp.has_focus();
                    if action.is_none() {
                        if keep_resp.clicked() {
                            action = Some(Action::KeepBackend);
                        } else if back_resp.clicked() {
                            action = Some(Action::RevertBackend);
                        }
                    }
                });
            } else {
                ui.label(text.as_str());
                if let Some(warn) = opengl_warning {
                    ui.colored_label(Color32::from_rgb(220, 80, 70), warn);
                }
                ui.horizontal(|ui| {
                    let keep_resp = ui.button(keep_label.as_str());
                    let back_resp = ui.button(back_label.as_str());
                    any_focused = keep_resp.has_focus() || back_resp.has_focus();
                    if action.is_none() {
                        if keep_resp.clicked() {
                            action = Some(Action::KeepBackend);
                        } else if back_resp.clicked() {
                            action = Some(Action::RevertBackend);
                        }
                    }
                });
            }
        });
        if action.is_none() && !any_focused && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
            action = Some(Action::KeepBackend);
        }
        if let Some(resp) = resp {
            ctx.move_to_top(resp.response.layer_id);
            if action.is_none() {
                ctx.memory_mut(|m| m.set_modal_layer(resp.response.layer_id));
            }
        }
        if action.is_some() {
            self.backend_trial = None;
            crate::pad_nav::clear_active_dialog(ctx);
            ctx.request_repaint();
        } else {
            crate::pad_nav::record_active_dialog(ctx);
        }
        action.into_iter().collect()
    }

    pub fn message(&mut self, ctx: &egui::Context) {
        let Some(text) = self.message.clone() else { return };
        let dismiss_key = ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::Enter));
        let mut dismiss = dismiss_key;
        if self.kiu_mode {
            let screen = ctx.content_rect();
            let width = (screen.width() - 48.0).clamp(280.0, 440.0);
            let win_resp = egui::Window::new("Notice")
                .id(egui::Id::new("kiu message"))
                .title_bar(false)
                .order(egui::Order::Foreground)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .frame(parchment_frame(18, 1.0))
                .min_width(width)
                .max_width(width)
                .show(ctx, |ui| {
                    setup_parchment_visuals(ui.visuals_mut());
                    let inner_w = width - 36.0;
                    ui.set_width(inner_w);
                    let (title_rect, _) = ui.allocate_exact_size(Vec2::new(inner_w, 34.0), egui::Sense::hover());
                    heavy_title(ui.painter(), "NOTICE", title_rect.center().x, title_rect.min.y, 0.85);
                    ui.add_space(6.0);
                    ui.add(egui::Label::new(RichText::new(text.as_str()).color(INK)).wrap());
                    ui.add_space(12.0);
                    let report = self.report.as_ref().filter(|(about, _)| *about == text).map(|(_, r)| r.clone());
                    ui.horizontal(|ui| {
                        let ok_w = 112.0;
                        let report_w = if report.is_some() { 172.0 } else { 0.0 };
                        let gap = if report.is_some() { 10.0 } else { 0.0 };
                        let lead = ((inner_w - ok_w - report_w - gap) * 0.5).max(0.0);
                        ui.add_space(lead);
                        if let Some(report) = report {
                            if parchment_button(ui, "Copy info for report", Vec2::new(report_w, 30.0), false).clicked() {
                                ui.ctx().copy_text(report.clone());
                                let _ = crate::android_bridge::copy_to_clipboard(&report);
                            }
                            ui.add_space(gap);
                        }
                        if parchment_button(ui, "OK", Vec2::new(ok_w, 30.0), true).clicked() {
                            dismiss = true;
                        }
                    });
                    ui.add_space(6.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("Press A / B / Esc to dismiss")
                                .small()
                                .color(Color32::from_rgb(96, 86, 76)),
                        );
                    });
                });
            if let Some(resp) = win_resp {
                ctx.move_to_top(resp.response.layer_id);
            }
        } else {
            egui::Window::new("Zakuro")
                .order(egui::Order::Foreground)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label(text.as_str());
                    ui.horizontal(|ui| {
                        if let Some((_, report)) = self.report.as_ref().filter(|(about, _)| *about == text) {
                            if ui.button("Copy info for a report").clicked() {
                                ui.ctx().copy_text(report.clone());
                                let _ = crate::android_bridge::copy_to_clipboard(report);
                            }
                        }
                        if ui.button("OK").clicked() {
                            dismiss = true;
                        }
                    });
                });
        }
        if dismiss {
            self.message = None;
            self.report = None;
        }
    }
}

/// a recompile's progress bar with where it is.
fn progress(ui: &mut egui::Ui, job: &Job) {
    let stage = job.stage();
    let text = match &stage {
        Stage::Downloading(arrived) => format!("downloading the compiler, {:.0}%", arrived * 100.0),
        Stage::Generating => "finding the code".to_owned(),
        Stage::Compiling { done, total } => format!("compiling {done} of {total}"),
        Stage::Installing => "installing".to_owned(),
        Stage::Done => "done".to_owned(),
        Stage::Failed(error) => format!("failed, {error}"),
    };
    let minutes = job.elapsed().as_secs() / 60;
    let seconds = job.elapsed().as_secs() % 60;
    ui.add(egui::ProgressBar::new(stage.fraction()).desired_width(220.0).text(format!("{text}, {minutes}:{seconds:02}")));
}

/// a key as a person would call it.
/// a line of the controls: the keys, each drawn as a cap, and what they do.
struct ControlRow {
    keys: Vec<String>,
    does: &'static str,
}

/// the keyboard and mouse controls in sections, for Kid Icarus Uprising,
/// whose port this is, from the keys bound now.
fn controls_sections(k: &Keys) -> Vec<(&'static str, Vec<ControlRow>)> {
    let row = |keys: Vec<String>, does| ControlRow { keys, does };
    let n = bind_name;
    let text = |name: &str| name.to_owned();
    vec![
        ("MOVE", {
            let mut rows = vec![
                row(vec![n(k.circle_up), n(k.circle_left), n(k.circle_down), n(k.circle_right)], "Move, twice to dash"),
                row(vec![text("Shift")], "Walk"),
                row(vec![n(k.r)], "Z-target / level camera"),
                row(vec![n(k.free_camera)], "Free camera pan"),
                row(vec![n(k.center_camera)], "Center camera behind Pit"),
            ];
            let mut zoom_keys = Vec::new();
            if k.camera_zoom_in != KeyBind::Unbound {
                zoom_keys.push(n(k.camera_zoom_in));
            }
            if k.camera_zoom_out != KeyBind::Unbound {
                zoom_keys.push(n(k.camera_zoom_out));
            }
            if !zoom_keys.is_empty() {
                rows.push(row(zoom_keys, "Camera zoom in / out"));
            }
            rows
        }),
        ("ATTACK", {
            let mut attack_keys = vec![n(k.l)];
            if k.zl != k.l {
                attack_keys.push(n(k.zl));
            }
            if k.l != KeyBind::Mouse(MouseBind::Left) && k.zl != KeyBind::Mouse(MouseBind::Left) {
                attack_keys.push(text("Left click"));
            }
            vec![row(attack_keys, "Fire, hold for more")]
        }),
        ("POWERS", vec![
            row(vec![n(k.left), n(k.right), text("Wheel")], "Pick a power"),
            row(vec![n(k.down)], "Use power"),
        ]),
        ("AIM", vec![
            row(vec![text("1"), text("2"), text("3")], "Off, air, land"),
            row(vec![text("Mouse")], "Aim in air, turn camera on land"),
            row(vec![n(k.toggle_bottom)], "Toggle classic bottom screen"),
            row(vec![n(k.toggle_team_bars)], "Toggle match team bars"),
            row(vec![text("H")], "Hide/show bottom screen on pause"),
        ]),
        ("MENUS", vec![
            row(vec![n(k.a), n(k.b)], "A, B"),
            row(vec![n(k.x), n(k.y)], "X, Y"),
            row(vec![n(k.start), n(k.select)], "Start, Select"),
            row(vec![n(k.up)], "D-pad up"),
            row(vec![text("Esc")], "Emulator menu"),
        ]),
    ]
}

/// Kid Icarus' menu colours: black ink on parchment, a red banner for what
/// matters most and a magenta to cyan flourish under titles.
pub(crate) const PAPER: Color32 = Color32::from_rgb(243, 235, 221);
pub(crate) const PAPER_LINE: Color32 = Color32::from_rgb(234, 224, 207);
pub(crate) const PAPER_SHADOW: Color32 = Color32::from_rgb(196, 183, 162);
pub(crate) const INK: Color32 = Color32::from_rgb(26, 20, 18);
pub(crate) const RED: Color32 = Color32::from_rgb(222, 32, 36);
pub(crate) const ORANGE: Color32 = Color32::from_rgb(250, 164, 40);
const MAGENTA: Color32 = Color32::from_rgb(232, 64, 196);
const BLUE: Color32 = Color32::from_rgb(84, 110, 240);
const CYAN: Color32 = Color32::from_rgb(64, 216, 232);
pub(crate) const SHADOW: Color32 = Color32::from_black_alpha(110);

/// `a` turned toward `b` by `t`, from 0 to 1.
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// the flourish's colour at `t` across it: magenta, then blue, then cyan.
fn rainbow(t: f32) -> Color32 {
    if t < 0.5 { mix(MAGENTA, BLUE, t * 2.0) } else { mix(BLUE, CYAN, t * 2.0 - 1.0) }
}

/// a leaf: a lozenge from `base`, `length` long toward `dir`.
fn leaf(painter: &egui::Painter, base: egui::Pos2, dir: Vec2, length: f32) {
    let side = Vec2::new(-dir.y, dir.x) * length * 0.28;
    let middle = base + dir * length * 0.5;
    painter.add(egui::Shape::convex_polygon(vec![base, middle + side, base + dir * length, middle - side], INK, egui::Stroke::NONE));
}

/// a black vine curling out of a corner, as on the game's parchment menus:
/// it grows from `at` along `along` and curls toward `inward`.
pub(crate) fn vine(painter: &egui::Painter, at: egui::Pos2, along: Vec2, inward: Vec2, size: f32) {
    // turning from `along` to `inward` is clockwise on screen when this is 1
    let turn = along.x * inward.y - along.y * inward.x;
    let width = size * 0.06;
    // a spiral round `centre`, starting `radius` out toward `from` and
    // winding in by `turn`; gives where it starts
    let spiral = |centre: egui::Pos2, from: Vec2, radius: f32, turn: f32, width: f32| {
        let start = from.y.atan2(from.x);
        let points: Vec<_> = (0..=40)
            .map(|i| {
                let t = i as f32 / 40.0;
                let angle = start + turn * t * std::f32::consts::TAU * 1.3;
                centre + Vec2::new(angle.cos(), angle.sin()) * radius * (1.0 - 0.75 * t)
            })
            .collect();
        painter.add(egui::Shape::line(points, egui::Stroke::new(width, INK)));
        centre + from * radius
    };
    let stem = |from: egui::Pos2, to: egui::Pos2, bow: Vec2, width: f32| {
        let points = [from, from + (to - from) * 0.4 + bow, to - (to - from) * 0.2 + bow, to];
        painter.add(egui::epaint::CubicBezierShape::from_points_stroke(points, false, Color32::TRANSPARENT, egui::Stroke::new(width, INK)));
    };
    // the long arm along the edge, ending in a curl that turns inward
    let curl = spiral(at + along * size * 0.95 + inward * size * 0.26, -inward, size * 0.26, turn, width);
    stem(at, curl, inward * size * 0.06, width);
    // a shorter arm down the side, curling the other way
    let side = spiral(at + inward * size * 0.7 + along * size * 0.2, -along, size * 0.18, -turn, width * 0.8);
    stem(at, side, along * size * 0.05, width * 0.8);
    for (k, a, i) in [(0.35, 0.6, 0.8), (0.6, 0.9, -0.2), (0.2, 0.3, 1.0)] {
        leaf(painter, at + along * size * k + inward * size * 0.03, (along * a + inward * i).normalized(), size * 0.26);
    }
    leaf(painter, at + inward * size * 0.35, (along * 0.9 + inward * 0.4).normalized(), size * 0.22);
}

/// a small heart, the game's coin, centred on `at`.
fn heart(painter: &egui::Painter, at: egui::Pos2, size: f32) {
    use egui::pos2;
    painter.circle_filled(pos2(at.x - size * 0.5, at.y - size * 0.25), size * 0.56, RED);
    painter.circle_filled(pos2(at.x + size * 0.5, at.y - size * 0.25), size * 0.56, RED);
    let points = vec![pos2(at.x - size * 1.04, at.y - size * 0.1), pos2(at.x + size * 1.04, at.y - size * 0.1), pos2(at.x, at.y + size * 1.1)];
    painter.add(egui::Shape::convex_polygon(points, RED, egui::Stroke::NONE));
}

/// a title as the game's menus draw it, centred on `middle` from `top`: heavy
/// ink with a white edge, over a ribbon thick in the middle and thin at the
/// ends, magenta to cyan, curling at both ends round a heart. gives the
/// ribbon's height.
pub(crate) fn heavy_title(painter: &egui::Painter, text: &str, middle: f32, top: f32, scale: f32) -> f32 {
    use egui::{pos2, vec2, FontId, Stroke};
    let unit = |v: f32| v * scale;
    let layout = |color| painter.layout_no_wrap(text.to_owned(), FontId::proportional(unit(19.0)), color);
    let (title, edge) = (layout(INK), layout(Color32::WHITE));
    // a white edge, then the ink twice a hair apart
    let title_at = pos2(middle - title.size().x / 2.0, top);
    for (dx, dy) in [(-1.0, -1.0), (0.0, -1.0), (1.0, -1.0), (-1.0, 0.0), (1.6, 0.0), (-1.0, 1.0), (0.0, 1.0), (1.6, 1.0)] {
        painter.galley(title_at + vec2(unit(dx * 1.4), unit(dy * 1.4)), edge.clone(), Color32::WHITE);
    }
    painter.galley(title_at, title.clone(), INK);
    painter.galley(title_at + vec2(unit(0.7), 0.0), title.clone(), INK);
    let y = top + title.size().y + unit(7.0);

    let half = title.size().x / 2.0 + unit(26.0);
    let steps = 48;
    for step in 0..steps {
        let (t0, t1) = (step as f32 / steps as f32, (step + 1) as f32 / steps as f32);
        let (x0, x1) = (middle - half + 2.0 * half * t0, middle - half + 2.0 * half * t1);
        // a gap for the heart
        if ((x0 + x1) / 2.0 - middle).abs() < unit(9.0) {
            continue;
        }
        let swell = 1.0 - (t0 + t1 - 1.0).abs();
        painter.line_segment([pos2(x0, y), pos2(x1, y)], Stroke::new(unit(0.8 + 2.4 * swell), rainbow((t0 + t1) / 2.0)));
    }
    for (end, side, color) in [(middle - half, -1.0, MAGENTA), (middle + half, 1.0, CYAN)] {
        let up = [pos2(end, y), pos2(end + side * unit(9.0), y), pos2(end + side * unit(9.0), y - unit(7.0)), pos2(end + side * unit(3.0), y - unit(6.0))];
        let down = [pos2(end, y), pos2(end + side * unit(6.0), y), pos2(end + side * unit(6.0), y + unit(5.0)), pos2(end + side * unit(2.0), y + unit(4.0))];
        for points in [up, down] {
            painter.add(egui::epaint::CubicBezierShape::from_points_stroke(points, false, Color32::TRANSPARENT, Stroke::new(unit(1.2), color)));
        }
    }
    heart(painter, pos2(middle, y), unit(4.5));
    y
}

/// lays the controls panel out at a scale, its sections in columns, painting
/// it at `at` when given, and says how big it is. it is drawn as the game's
/// own menus are: ink on parchment with vines in the corners, a heavy title
/// over a rainbow flourish, headings on slanted black plates, keys as white
/// pills and a black strip of advice at the foot.
fn controls_panel(
    painter: &egui::Painter,
    columns: &[&[(&str, Vec<ControlRow>)]],
    scale: f32,
    at: Option<egui::Pos2>,
    active: &str,
) -> Vec2 {
    use egui::{pos2, vec2, CornerRadius, FontId, Rect, Shape, Stroke, StrokeKind};
    const TIP: &str = "The aim in use is lit in red";
    let unit = |v: f32| v * scale;
    let (pad, cap_h, cap_pad, gap, row_gap, section_gap, column_gap) =
        (unit(14.0), unit(19.0), unit(7.0), unit(4.0), unit(5.0), unit(10.0), unit(22.0));
    let (plate_pad, slant, footer_h) = (unit(7.0), unit(4.0), unit(20.0));
    let layout = |text: &str, size: f32, color| painter.layout_no_wrap(text.to_owned(), FontId::proportional(unit(size)), color);
    let title = layout("CONTROLS", 19.0, INK);
    let tip = layout(TIP, 11.0, Color32::WHITE);
    let plate = |name: &str| layout(name, 10.0, Color32::WHITE).size() + vec2(2.0 * plate_pad + slant, unit(4.0));
    let plate_h = plate("MOVE").y;
    let row_width = |row: &ControlRow| {
        let caps: f32 = row.keys.iter().map(|key| layout(key, 11.0, INK).size().x + 2.0 * cap_pad + gap).sum();
        caps + unit(6.0) + layout(row.does, 12.0, INK).size().x
    };
    let column_size = |sections: &[(&str, Vec<ControlRow>)]| {
        let rows_width = sections.iter().flat_map(|(_, rows)| rows).map(row_width).fold(0.0, f32::max);
        let width = sections.iter().map(|(name, _)| plate(name).x).fold(rows_width, f32::max);
        let rows = sections.iter().map(|(_, rows)| rows.len()).sum::<usize>() as f32;
        let height = sections.len() as f32 * (plate_h + unit(5.0))
            + rows * (cap_h + row_gap)
            + (sections.len() as f32 - 1.0).max(0.0) * section_gap;
        vec2(width, height)
    };
    let sizes: Vec<Vec2> = columns.iter().map(|column| column_size(column)).collect();
    let body = vec2(
        sizes.iter().map(|size| size.x).sum::<f32>() + column_gap * (sizes.len() as f32 - 1.0),
        sizes.iter().map(|size| size.y).fold(0.0, f32::max),
    );
    // room beside the title for the vines in the corners
    let inner_width = body.x.max(title.size().x + unit(100.0)).max(tip.size().x + unit(16.0));
    let width = inner_width + 2.0 * pad;
    let height = pad + title.size().y + unit(17.0) + body.y + unit(10.0) + footer_h;
    let Some(at) = at else { return vec2(width, height) };

    let panel = Rect::from_min_size(at, vec2(width, height));
    let corner = unit(8.0);
    painter.rect_filled(panel.translate(vec2(unit(3.0), unit(4.0))), corner, SHADOW);
    painter.rect_filled(panel, corner, PAPER);
    // the faint ruled lines of the game's parchment
    let mut line = panel.min.y + corner;
    while line < panel.max.y - footer_h {
        painter.line_segment([pos2(panel.min.x + unit(2.0), line), pos2(panel.max.x - unit(2.0), line)], Stroke::new(unit(1.0), PAPER_LINE));
        line += unit(5.0);
    }
    let vine_at = unit(7.0);
    vine(painter, panel.min + vec2(vine_at, vine_at), vec2(1.0, 0.0), vec2(0.0, 1.0), unit(40.0));
    vine(painter, pos2(panel.max.x - vine_at, panel.min.y + vine_at), vec2(-1.0, 0.0), vec2(0.0, 1.0), unit(40.0));

    let middle = panel.center().x;
    let top = heavy_title(painter, "CONTROLS", middle, panel.min.y + pad, scale) + unit(10.0);

    let mut left = panel.min.x + pad + (inner_width - body.x) / 2.0;
    for (column, size) in columns.iter().zip(&sizes) {
        let mut y = top;
        for (index, (name, rows)) in column.iter().enumerate() {
            if index > 0 {
                y += section_gap;
            }
            // the heading on a slanted plate, black, or a red banner for the attack
            let label = layout(name, 10.0, Color32::WHITE);
            let size = plate(name);
            let points = vec![pos2(left + slant, y), pos2(left + size.x, y), pos2(left + size.x - slant, y + size.y), pos2(left, y + size.y)];
            let (fill, edge) = if *name == "ATTACK" { (RED, Stroke::new(unit(1.4), ORANGE)) } else { (INK, Stroke::NONE) };
            painter.add(Shape::convex_polygon(points, fill, edge));
            painter.galley(pos2(left + plate_pad + slant / 2.0, y + (size.y - label.size().y) / 2.0), label, Color32::WHITE);
            y += plate_h + unit(5.0);
            for row in rows {
                let mut x = left;
                for key in &row.keys {
                    // a key: a white pill on its shadow, red for the aim in use
                    let lit = *name == "AIM" && key == active;
                    let label = layout(key, 11.0, if lit { Color32::WHITE } else { INK });
                    let cap = Rect::from_min_size(pos2(x, y), vec2(label.size().x + 2.0 * cap_pad, cap_h));
                    let round = CornerRadius::same((cap_h / 2.0).round() as u8);
                    painter.rect_filled(cap.translate(vec2(0.0, unit(1.8))), round, PAPER_SHADOW);
                    painter.rect_filled(cap, round, if lit { RED } else { Color32::WHITE });
                    let stroke = if lit { Stroke::new(unit(1.8), ORANGE) } else { Stroke::new(unit(1.1), INK) };
                    painter.rect_stroke(cap, round, stroke, StrokeKind::Inside);
                    painter.galley(cap.center() - label.size() / 2.0, label, INK);
                    x = cap.max.x + gap;
                }
                let does = layout(row.does, 12.0, INK);
                painter.galley(pos2(x + unit(6.0), y + (cap_h - does.size().y) / 2.0), does, INK);
                y += cap_h + row_gap;
            }
        }
        left += size.x + column_gap;
    }

    // the black strip at the foot, as the game explains its menus
    let c = corner.round() as u8;
    let footer = Rect::from_min_max(pos2(panel.min.x, panel.max.y - footer_h), panel.max);
    painter.rect_filled(footer, CornerRadius { nw: 0, ne: 0, sw: c, se: c }, INK);
    painter.galley(footer.center() - tip.size() / 2.0, tip, Color32::WHITE);
    painter.rect_stroke(panel, corner, Stroke::new(unit(1.5), INK), StrokeKind::Inside);
    vec2(width, height)
}

/// the sections split, in order, into this many columns of about as many rows.
fn split_columns<'a>(sections: &'a [(&'a str, Vec<ControlRow>)], count: usize) -> Vec<&'a [(&'a str, Vec<ControlRow>)]> {
    let weight = |(_, rows): &(&str, Vec<ControlRow>)| rows.len() + 1;
    let total: usize = sections.iter().map(weight).sum();
    let mut columns = Vec::new();
    let (mut start, mut taken) = (0, 0);
    for (index, section) in sections.iter().enumerate() {
        taken += weight(section);
        let target = total * (columns.len() + 1) / count;
        if taken >= target && columns.len() + 1 < count && index + 1 < sections.len() {
            columns.push(&sections[start..=index]);
            start = index + 1;
        }
    }
    columns.push(&sections[start..]);
    columns
}

/// draws the controls panel where it shows biggest, in whichever free
/// rectangle, in points, and however many columns suit it, up to its full
/// size, and nowhere when it would be too small to read. it only paints, so
/// clicks go through to the screens.
// ponytail: a switch for the keyboard/mouse controls panel and its setting; disabled on Android.
pub const CONTROLS_HINT_ENABLED: bool = !cfg!(target_os = "android");

pub fn controls_hint(ctx: &egui::Context, free: &[egui::Rect], keys: &Keys, active: &str) {
    const SMALLEST: f32 = 0.6;
    const MARGIN: f32 = 8.0;
    let sections = controls_sections(keys);
    let painter = ctx.layer_painter(egui::LayerId::background());
    let layouts: Vec<_> = (1..=3).map(|count| split_columns(&sections, count)).collect();
    let best = free
        .iter()
        .flat_map(|rect| layouts.iter().map(move |columns| (rect, columns)))
        .map(|(rect, columns)| {
            let full = controls_panel(&painter, columns, 1.0, None, active);
            let scale = ((rect.width() - MARGIN) / full.x).min((rect.height() - MARGIN) / full.y).min(1.0);
            (rect, columns, scale)
        })
        .max_by(|a, b| a.2.total_cmp(&b.2));
    let Some((rect, columns, scale)) = best else { return };
    if scale < SMALLEST {
        return;
    }
    let size = controls_panel(&painter, columns, scale, None, active);
    controls_panel(&painter, columns, scale, Some(rect.center() - size / 2.0), active);
}

#[cfg(test)]
mod controls_tests {
    use super::*;

    #[test]
    fn controls_split_into_columns_in_order_without_losing_any() {
        let sections = controls_sections(&Keys::default());
        for count in 1..=3 {
            let columns = split_columns(&sections, count);
            assert_eq!(columns.len(), count);
            let names: Vec<_> = columns.iter().flat_map(|column| column.iter().map(|(name, _)| *name)).collect();
            assert_eq!(names, ["MOVE", "ATTACK", "POWERS", "AIM", "MENUS"]);
        }
    }
}

pub fn key_name(key: KeyCode) -> String {
    let name = format!("{key:?}");
    for prefix in ["Key", "Digit", "Arrow"] {
        if let Some(rest) = name.strip_prefix(prefix) {
            return rest.to_owned();
        }
    }
    name
}

/// Human-readable label for a single binding component.
pub fn atom_name(atom: InputAtom) -> String {
    match atom {
        InputAtom::Mod(ModifierKey::Ctrl) => "Ctrl".to_owned(),
        InputAtom::Mod(ModifierKey::Shift) => "Shift".to_owned(),
        InputAtom::Mod(ModifierKey::Alt) => "Alt".to_owned(),
        InputAtom::Mod(ModifierKey::Super) => "Super".to_owned(),
        InputAtom::Key(code) => key_name(code),
        InputAtom::Mouse(MouseBind::Left) => "Left Click".to_owned(),
        InputAtom::Mouse(MouseBind::Right) => "Right Click".to_owned(),
        InputAtom::Mouse(MouseBind::Middle) => "Middle Click".to_owned(),
        InputAtom::Mouse(MouseBind::Back) => "Mouse 4".to_owned(),
        InputAtom::Mouse(MouseBind::Forward) => "Mouse 5".to_owned(),
        InputAtom::Mouse(MouseBind::WheelUp) => "Scroll Up".to_owned(),
        InputAtom::Mouse(MouseBind::WheelDown) => "Scroll Down".to_owned(),
        InputAtom::Mouse(MouseBind::Other(n)) => format!("Mouse {n}"),
    }
}

/// Human-readable label for a keyboard, mouse/scroll, or multi-key combo binding.
pub fn bind_name(bind: KeyBind) -> String {
    match bind {
        KeyBind::Key(code) => key_name(code),
        KeyBind::Mouse(mb) => atom_name(InputAtom::Mouse(mb)),
        KeyBind::Combo { parts, len } => parts[..len as usize]
            .iter()
            .map(|&atom| atom_name(atom))
            .collect::<Vec<_>>()
            .join(" + "),
        KeyBind::Unbound => "Unbound".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_background_fills_the_area_without_stretching() {
        // a square picture in a wide area loses its top and bottom
        let wide = cover(Vec2::new(200.0, 100.0), [100, 100]);
        assert_eq!((wide.min.x, wide.max.x), (0.0, 1.0));
        assert_eq!((wide.min.y, wide.max.y), (0.25, 0.75));
        // and in a tall one its sides
        let tall = cover(Vec2::new(100.0, 200.0), [100, 100]);
        assert_eq!((tall.min.x, tall.max.x), (0.25, 0.75));
        assert_eq!((tall.min.y, tall.max.y), (0.0, 1.0));
    }

    #[test]
    fn big_pictures_are_scaled_down_keeping_their_shape() {
        let path = std::env::temp_dir().join(format!("zakuro-background-{}.png", std::process::id()));
        image::RgbaImage::from_pixel(BACKGROUND_SIDE * 2, BACKGROUND_SIDE, image::Rgba([10, 20, 30, 255])).save(&path).unwrap();
        let decoded = decode(&path);
        std::fs::remove_file(&path).ok();
        let decoded = decoded.unwrap();
        assert_eq!(decoded.size, [BACKGROUND_SIDE as usize, BACKGROUND_SIDE as usize / 2]);
        assert_eq!(decoded.pixels[0].to_array(), [10, 20, 30, 255]);
        assert!(decode(Path::new("/nowhere/at/all.png")).is_err());
    }

    /// the settings stay inside a short screen, scrolling in it instead of
    /// running past its bottom.
    #[test]
    fn the_settings_fit_a_short_screen() {
        let ctx = egui::Context::default();
        let mut menus = Menus { settings_open: true, ..Menus::default() };
        let mut settings = Settings::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(800.0, 360.0));
        for _ in 0..3 {
            let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            ctx.run_ui(input, |ui| {
                menus.settings(ui.ctx(), &mut settings);
            })
            .drop_without_applying_deltas();
        }
        let window = ctx.memory(|memory| memory.area_rect(egui::Id::new("settings"))).unwrap();
        assert!(screen.contains_rect(window), "{window:?} in {screen:?}");
    }

    #[test]
    fn keys_have_short_names() {
        assert_eq!(key_name(KeyCode::KeyX), "X");
        assert_eq!(key_name(KeyCode::ArrowUp), "Up");
        assert_eq!(key_name(KeyCode::Digit1), "1");
        assert_eq!(key_name(KeyCode::Enter), "Enter");
        assert_eq!(bind_name(KeyBind::Key(KeyCode::KeyW)), "W");
        assert_eq!(bind_name(KeyBind::Mouse(MouseBind::Left)), "Left Click");
        assert_eq!(bind_name(KeyBind::Mouse(MouseBind::Right)), "Right Click");
        assert_eq!(bind_name(KeyBind::Mouse(MouseBind::Middle)), "Middle Click");
        assert_eq!(bind_name(KeyBind::Mouse(MouseBind::Back)), "Mouse 4");
        assert_eq!(bind_name(KeyBind::Mouse(MouseBind::Forward)), "Mouse 5");
        assert_eq!(bind_name(KeyBind::Mouse(MouseBind::WheelUp)), "Scroll Up");
        assert_eq!(bind_name(KeyBind::Mouse(MouseBind::WheelDown)), "Scroll Down");
        assert_eq!(bind_name(KeyBind::Mouse(MouseBind::Other(6))), "Mouse 6");
        assert_eq!(
            bind_name(KeyBind::combo([
                InputAtom::Mod(ModifierKey::Ctrl),
                InputAtom::Mouse(MouseBind::WheelUp),
            ])),
            "Ctrl + Scroll Up"
        );
        assert_eq!(
            bind_name(KeyBind::combo([
                InputAtom::Mod(ModifierKey::Ctrl),
                InputAtom::Mod(ModifierKey::Shift),
                InputAtom::Mouse(MouseBind::Left),
            ])),
            "Ctrl + Shift + Left Click"
        );
    }

    #[test]
    fn rebind_capture_handles_single_keys_modifiers_combos_and_wheel() {
        let mut cap = RebindCapture::default();

        // Single regular key commits on release.
        assert_eq!(cap.on_press(InputAtom::Key(KeyCode::KeyE)), None);
        assert_eq!(cap.preview_label().as_deref(), Some("E + ..."));
        assert_eq!(
            cap.on_release(InputAtom::Key(KeyCode::KeyE)),
            Some(KeyBind::Key(KeyCode::KeyE))
        );

        // Single modifier key stays side-specific (e.g. ShiftLeft for Sprint).
        assert_eq!(cap.on_press(InputAtom::Key(KeyCode::ShiftLeft)), None);
        assert_eq!(cap.preview_label().as_deref(), Some("Shift + ..."));
        assert_eq!(
            cap.on_release(InputAtom::Key(KeyCode::ShiftLeft)),
            Some(KeyBind::Key(KeyCode::ShiftLeft))
        );

        // Holding Ctrl and scrolling WheelUp commits immediately as normalized Ctrl + Scroll Up.
        assert_eq!(cap.on_press(InputAtom::Key(KeyCode::ControlLeft)), None);
        assert_eq!(
            cap.on_press(InputAtom::Mouse(MouseBind::WheelUp)),
            Some(KeyBind::combo([
                InputAtom::Mod(ModifierKey::Ctrl),
                InputAtom::Mouse(MouseBind::WheelUp),
            ]))
        );
        assert_eq!(cap.preview_label(), None);

        // Non-modifier multi-key chord (Q + E) commits on first key release.
        assert_eq!(cap.on_press(InputAtom::Key(KeyCode::KeyQ)), None);
        assert_eq!(cap.on_press(InputAtom::Key(KeyCode::KeyE)), None);
        assert_eq!(
            cap.on_release(InputAtom::Key(KeyCode::KeyE)),
            Some(KeyBind::combo([
                InputAtom::Key(KeyCode::KeyQ),
                InputAtom::Key(KeyCode::KeyE),
            ]))
        );
        // Releasing the trailing Q after commit is ignored cleanly.
        assert_eq!(cap.on_release(InputAtom::Key(KeyCode::KeyQ)), None);

        // Holding Ctrl and clicking the active rebind button commits Ctrl + Left Click.
        assert_eq!(cap.on_press(InputAtom::Key(KeyCode::ControlRight)), None);
        assert_eq!(
            cap.commit_with(InputAtom::Mouse(MouseBind::Left)),
            KeyBind::combo([
                InputAtom::Mod(ModifierKey::Ctrl),
                InputAtom::Mouse(MouseBind::Left),
            ])
        );

        // Bare Left Click with nothing held commits Mouse(Left).
        assert_eq!(
            cap.commit_with(InputAtom::Mouse(MouseBind::Left)),
            KeyBind::Mouse(MouseBind::Left)
        );

        // 4-part chord auto-commits on the 4th simultaneous press.
        assert_eq!(cap.on_press(InputAtom::Key(KeyCode::ControlLeft)), None);
        assert_eq!(cap.on_press(InputAtom::Key(KeyCode::ShiftLeft)), None);
        assert_eq!(cap.on_press(InputAtom::Key(KeyCode::AltLeft)), None);
        assert_eq!(
            cap.on_press(InputAtom::Key(KeyCode::KeyZ)),
            Some(KeyBind::combo([
                InputAtom::Mod(ModifierKey::Ctrl),
                InputAtom::Mod(ModifierKey::Shift),
                InputAtom::Mod(ModifierKey::Alt),
                InputAtom::Key(KeyCode::KeyZ),
            ]))
        );
    }

    #[test]
    fn kiu_setup_and_esc_menu_render_cleanly() {
        let ctx = egui::Context::default();
        let mut menus = Menus { kiu_mode: true, menu_open: true, ..Menus::default() };
        let notice = kiu_common::RomNotice::wrong_title("jp.cci", 0x0004_0000_0003_0000, "Drop ROM here");
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1280.0, 720.0));
        let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        ctx.run_ui(input.clone(), |ui| {
            let setup_actions = menus.kiu_setup(
                ui,
                &KiuSetupStage::NeedsRom { notice: Some(&notice), hovered_file: false },
            );
            assert!(setup_actions.is_empty());
            let empty_slots: [Option<String>; 9] = std::array::from_fn(|_| None);
            let game_actions = menus.game(ui, "Kid Icarus: Uprising", Some(60.0), true, false, &[], &empty_slots);
            assert!(game_actions.is_empty());
        })
        .drop_without_applying_deltas();
        assert!(ctx.memory(|m| m.area_rect(egui::Id::new("kiu setup"))).is_some());

        ctx.run_ui(input, |ui| {
            let compiling_actions = menus.kiu_setup(
                ui,
                &KiuSetupStage::Compiling {
                    stage: "Compiling AOT",
                    fraction: 0.45,
                    detail: "100 / 220",
                },
            );
            assert!(compiling_actions.is_empty());
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn kiu_nickname_keyboard_accepts_typing_enter_confirm_and_escape_cancel() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1280.0, 720.0));
        let mut menus = Menus { kiu_mode: true, ..Menus::default() };
        let mut pad_focus = crate::pad_nav::PadFocusState::default();
        let request = Request {
            text: String::new(),
            hint: "Enter nickname".to_owned(),
            max_length: 10,
            buttons: vec!["Cancel".to_owned(), "OK".to_owned()],
            valid: zakuro_core::services::keyboard::Valid::NotEmptyNotBlank,
        };
        let mut time = 0.0;
        let mut run_frame = |events: Vec<egui::Event>, menus: &mut Menus, focus: &mut crate::pad_nav::PadFocusState| {
            time += 0.02;
            let mut raw = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(time),
                events,
                ..Default::default()
            };
            focus.inject_into_raw_input(&ctx, &mut raw);
            let mut action = None;
            ctx.run_ui(raw, |ui| {
                action = menus.keyboard(ui.ctx(), &request);
                focus.post_frame(ui.ctx());
            })
            .drop_without_applying_deltas();
            action
        };

        // Frame 1 opens Keyboard dialog and focuses TextEdit; idle frames must keep focus.
        assert!(run_frame(Vec::new(), &mut menus, &mut pad_focus).is_none());
        assert!(ctx.egui_wants_keyboard_input());
        assert!(run_frame(Vec::new(), &mut menus, &mut pad_focus).is_none());
        assert!(ctx.egui_wants_keyboard_input());

        // Typing characters across frames enters nickname cleanly.
        assert!(run_frame(vec![egui::Event::Text("Pi".to_owned())], &mut menus, &mut pad_focus).is_none());
        assert!(run_frame(vec![egui::Event::Text("t".to_owned())], &mut menus, &mut pad_focus).is_none());
        assert_eq!(menus.typing.as_ref().map(|(_, s)| s.as_str()), Some("Pit"));

        // Pressing Enter confirms button 1 ("OK") with the typed nickname.
        let confirmed = run_frame(
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: Some(egui::Key::Enter),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            &mut menus,
            &mut pad_focus,
        );
        assert!(matches!(confirmed, Some(Action::Keyboard(ref s, 1)) if s == "Pit"));
        assert!(menus.typing.is_none());

        // Re-opening and pressing Escape cancels with button 0 ("Cancel").
        assert!(run_frame(Vec::new(), &mut menus, &mut pad_focus).is_none());
        let cancelled = run_frame(
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: Some(egui::Key::Escape),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            &mut menus,
            &mut pad_focus,
        );
        assert!(matches!(cancelled, Some(Action::Keyboard(_, 0))));
    }

    #[test]
    fn fps_badge_and_update_toast_stay_single_line_across_digit_growth() {
        let ctx = egui::Context::default();
        let mut menus = Menus { kiu_mode: true, ..Menus::default() };
        menus.toast = Some(("Update available: v0.3.5".to_owned(), std::time::Instant::now()));

        let mut render = |fps: f32| -> (f32, f32) {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), Vec2::new(1280.0, 720.0))),
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                menus.draw_toast(ui.ctx());
                menus.draw_fps_badge(ui.ctx(), fps);
            })
            .drop_without_applying_deltas();
            let fps_h = ctx
                .memory(|m| m.area_rect(egui::Id::new("fps")))
                .map(|r| r.height())
                .unwrap_or(0.0);
            let toast_h = ctx
                .memory(|m| m.area_rect(egui::Id::new("toast")))
                .map(|r| r.height())
                .unwrap_or(0.0);
            (fps_h, toast_h)
        };

        let (h60, toast_h) = render(60.0);
        let (h120, _) = render(120.0);
        let (h240, _) = render(240.0);
        assert!(h60 > 0.0 && h60 < 36.0, "60 fps badge must be single-line, got height {h60}");
        assert!(
            (h120 - h60).abs() < 1.0 && (h240 - h60).abs() < 1.0,
            "FPS badge must not wrap onto a second line when digits grow (60={h60}, 120={h120}, 240={h240})"
        );
        assert!(toast_h > 0.0 && toast_h < 44.0, "update toast must stay compact single-line, got height {toast_h}");
    }

    #[test]
    fn backend_confirm_clamps_countdown_and_handles_escape_and_enter() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), Vec2::new(1280.0, 720.0));
        let mut menus = Menus { kiu_mode: true, ..Menus::default() };
        menus.backend_trial = Some((
            "OpenGL",
            "Vulkan",
            std::time::Instant::now() + std::time::Duration::from_secs(15),
        ));

        let run = |menus: &mut Menus, key: Option<egui::Key>| -> (Vec<Action>, Vec<String>) {
            let mut input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            if let Some(k) = key {
                input.events.extend(crate::pad_nav::key_tap_events(k, egui::Modifiers::NONE));
            }
            let mut actions = Vec::new();
            let mut out = ctx.run_ui(input, |ui| {
                actions = menus.backend_confirm(ui.ctx());
            });
            out.textures_delta.clear();
            let mut texts = Vec::new();
            fn collect(shape: &egui::Shape, texts: &mut Vec<String>) {
                match shape {
                    egui::Shape::Text(t) => texts.push(t.galley.text().to_owned()),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, texts)),
                    _ => {}
                }
            }
            for c in &out.shapes {
                collect(&c.shape, &mut texts);
            }
            (actions, texts)
        };

        // Initial 15s deadline must show "15 s", never "16 s" (frame 0 is egui's window sizing pass).
        let (actions0, _) = run(&mut menus, None);
        assert!(actions0.is_empty());
        let (actions, texts) = run(&mut menus, None);
        assert!(actions.is_empty());
        assert!(texts.iter().any(|t| t.contains("15 s")), "expected 15 s countdown, got: {texts:?}");
        assert!(!texts.iter().any(|t| t.contains("16 s")), "countdown must never show 16 s");
        assert!(
            texts.iter().any(|t| t.contains("OpenGL (Software)") && t.contains("not performant")),
            "OpenGL trial popup must warn that OpenGL (Software) is not performant, got: {texts:?}"
        );

        // Escape reverts immediately and clears backend_trial.
        let (actions, _) = run(&mut menus, Some(egui::Key::Escape));
        assert!(matches!(actions.as_slice(), [Action::RevertBackend]));
        assert!(menus.backend_trial.is_none());

        // Enter (when neither button is focused) falls back to KeepBackend.
        menus.backend_trial = Some((
            "OpenGL",
            "Vulkan",
            std::time::Instant::now() + std::time::Duration::from_secs(10),
        ));
        let (actions, _) = run(&mut menus, Some(egui::Key::Enter));
        assert!(matches!(actions.as_slice(), [Action::KeepBackend]));
        assert!(menus.backend_trial.is_none());
    }

    #[test]
    fn stagger_fly_in_up_cascades_distinct_rows_and_keeps_same_row_together() {
        let ctx = egui::Context::default();
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 400.0)));
        let mut out = ctx.run_ui(raw, |ui| {
            let layer_id = ui.layer_id();
            let start = ui.ctx().graphics_mut(|g| g.entry(layer_id).next_idx());
            let painter = ui.painter();
            // Row 0: two overlapping rects (label + control on same row) at y = 20..40.
            painter.rect_filled(egui::Rect::from_min_max(egui::pos2(10.0, 20.0), egui::pos2(100.0, 40.0)), 0.0, Color32::WHITE);
            painter.rect_filled(egui::Rect::from_min_max(egui::pos2(120.0, 22.0), egui::pos2(240.0, 38.0)), 0.0, Color32::WHITE);
            // Row 1: distinct row below gap at y = 52..72.
            painter.rect_filled(egui::Rect::from_min_max(egui::pos2(10.0, 52.0), egui::pos2(240.0, 72.0)), 0.0, Color32::WHITE);
            // Row 2: distinct row further down at y = 84..104.
            painter.rect_filled(egui::Rect::from_min_max(egui::pos2(10.0, 84.0), egui::pos2(240.0, 104.0)), 0.0, Color32::WHITE);
            Menus::stagger_fly_in_up(ui.ctx(), layer_id, start, 0.25);
        });
        out.textures_delta.clear();
        let rects: Vec<egui::Rect> = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Rect(r) => Some(r.rect),
                _ => None,
            })
            .collect();
        assert_eq!(rects.len(), 4);
        // Row 0's two elements must translate by the exact same dy.
        let dy0_a = rects[0].min.y - 20.0;
        let dy0_b = rects[1].min.y - 22.0;
        assert!((dy0_a - dy0_b).abs() < 1e-4, "same-row elements split: {dy0_a} vs {dy0_b}");
        // Row 1 and Row 2 lag progressively further below their target positions than Row 0.
        let dy1 = rects[2].min.y - 52.0;
        let dy2 = rects[3].min.y - 84.0;
        assert!(dy0_a > 0.0 && dy1 > dy0_a && dy2 > dy1, "expected cascading upward stagger: {dy0_a}, {dy1}, {dy2}");
    }
}

/// Multiplies a painted `egui::Shape`'s opacity without cloning text galleys.
fn multiply_shape_opacity(shape: &mut egui::Shape, alpha: f32) {
    let a = alpha.clamp(0.0, 1.0);
    match shape {
        egui::Shape::Noop | egui::Shape::Callback(_) => {}
        egui::Shape::Vec(shapes) => {
            for s in shapes {
                multiply_shape_opacity(s, a);
            }
        }
        egui::Shape::Text(text) => {
            text.opacity_factor *= a;
            text.underline.color = text.underline.color.gamma_multiply(a);
        }
        other => {
            egui::epaint::shape_transform::adjust_colors(other, move |c| {
                *c = c.gamma_multiply(a);
            });
        }
    }
}

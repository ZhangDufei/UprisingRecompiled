//! Shared Kid Icarus: Uprising (USA `0004000000030100`, Europe
//! `0004000000030200`, & Japan `0004000000030000`) single-screen 16:9 UI state
//! machine, guest pause-menu inspection, and screen-to-3DS touch coordinate mapping.
//!
//! Used by both the Nintendo Switch frontend (`uprising_nx`) and the desktop PC
//! frontend (`zakuro`) so all 10 merged 16:9 hubs, touch hitboxes, and battle
//! presentation transitions stay in lockstep across platforms.

use std::sync::atomic::{AtomicI32, Ordering};

use zakuro_core::memory::Memory;
use zakuro_gpu::backend::{FUSE_DECK_WIDTH, TOP_WIDTH};
use zakuro_gpu::{Flags, ScreenLayout};

pub mod aot_overrides;
pub mod hints;
pub mod releases;
pub mod rom;

pub use aot_overrides::{
    air_fov_offset, aot_compile_options, default_plugin_state, expand_land_pitch,
    land_camera_distance, land_fov_offset, movie_active, multiplayer_active, native_60fps_active,
    native_60fps_wanted, overrides_for, reposition_dash_lock_on_only, reset_60fps_runtime_state,
    reticle_scale, set_air_fov_offset, set_expand_land_pitch, set_land_camera_distance,
    set_land_fov_offset, set_movie_active, set_multiplayer_active, set_native_60fps_wanted,
    set_reposition_dash_lock_on_only, set_reticle_scale, set_target_aspect, set_together_active,
    target_aspect, together_active, AIR_FOV_OFFSET_MAX_DEG, AIR_FOV_OFFSET_MIN_DEG,
    CLASSIC_4X3_ASPECT, CONSOLE_ASPECT, KIU_EUR_OVERRIDE_ADDRS, KIU_JPN_OVERRIDE_ADDRS,
    KIU_USA_OVERRIDE_ADDRS, LAND_CAMERA_DISTANCE_MAX, LAND_CAMERA_DISTANCE_MIN,
    LAND_FOV_OFFSET_MAX_DEG, LAND_FOV_OFFSET_MIN_DEG, RETICLE_SCALE_MAX, RETICLE_SCALE_MIN,
    WIDE_16X10_ASPECT, WIDE_16X9_ASPECT, WIDE_21X9_ASPECT,
};
pub use hints::{
    builtin_hints, canonical_kiu_product_code, canonical_kiu_program_id, default_text_hash,
    is_kiu_program_id, parse_hints_text, KIU_EUR_PROGRAM_ID, KIU_EUR_TEXT_HASH, KIU_JPN_PROGRAM_ID,
    KIU_USA_PROGRAM_ID, KIU_USA_TEXT_HASH,
};
pub use releases::{identify_release, KnownRelease, ReleaseMatch, KIU_KNOWN_RELEASES};
pub use rom::{validate_kiu_rom, validate_kiu_usa_rom, RomNotice};

/// Release tagline displayed beside the version stamp on the Title Screen and in Settings.
pub const VERSION_TAGLINE: &str = "Tirelessness";

/// Logical top-screen width at 240p for `4:3` CRT (`320.0`).
pub const CLASSIC_4X3_WIDTH: f32 = 240.0 * CLASSIC_4X3_ASPECT;
/// Logical top-screen width at 240p for `16:10` (`384.0`).
pub const WIDE_16X10_WIDTH: f32 = 240.0 * WIDE_16X10_ASPECT;

/// Returns the effective top-screen logical width (at 240p console height) for
/// the active KIU layout and title state.
///
/// - At `4:3` (`320.0`) and `16:10` (`384.0`), battles, cutscenes, and `TopOnly`
///   render natively at `preferred_top_width`, while merged 16:9 hubs use
///   `FUSE_DECK_WIDTH` (`426.67`) so touch hitboxes and 1:1 compositing stay
///   aligned cleanly (lightly letterboxed on 4:3 and 16:10).
/// - At `5:3` (`400.0`) and `16:9` (`426.67`), returns `preferred_top_width` as-is.
/// - At `21:9` (`560.0`), battles and cutscenes expand to the full `21:9` width,
///   while scripted / merged menus and the title screen cap cleanly to `16:9`
///   (`FUSE_DECK_WIDTH`) so menus remain centered and well-proportioned without
///   horizontal stretch.
pub fn effective_top_width(preferred_top_width: f32, layout: ScreenLayout, on_title: bool) -> f32 {
    let clamped = if preferred_top_width.is_finite() {
        preferred_top_width.max(CLASSIC_4X3_WIDTH)
    } else {
        TOP_WIDTH
    };
    let is_scripted_menu = on_title
        || matches!(
            layout,
            ScreenLayout::FuseSplitDeck
                | ScreenLayout::FiendsCauldron
                | ScreenLayout::ChapterSelect
                | ScreenLayout::ModeSelect
                | ScreenLayout::SoloHub
                | ScreenLayout::FileSelect
                | ScreenLayout::WeaponSelect
                | ScreenLayout::Pause
                | ScreenLayout::Together
                | ScreenLayout::NewFileProfile
                | ScreenLayout::UnifiedMenu
        );
    if is_scripted_menu {
        if clamped < TOP_WIDTH - 1.0 && layout != ScreenLayout::TopOnly {
            FUSE_DECK_WIDTH
        } else if clamped > FUSE_DECK_WIDTH {
            FUSE_DECK_WIDTH
        } else {
            clamped
        }
    } else {
        clamped
    }
}

/// Host mailbox fourth word (`HOST_MAILBOX_VADDR + 12`) values written by KIU overrides.
pub const GAME_ON_FOOT: u32 = 1;
pub const GAME_FLYING: u32 = 2;
pub const GAME_VEHICLE: u32 = 3;

/// Host mailbox fifth word (`HOST_MAILBOX_VADDR + 16`) bitflags for dedicated
/// on-foot Sprint / Dodge button mode (Issue #7).
pub const MAILBOX_SPRINT_WORD: usize = 4;
/// Suppress KIU's native Circle Pad stick-flick dash detector (`f_0060F94C`)
/// while on foot so normal movement gives instant full-speed walking with zero
/// accidental dashes or sprint attacks.
pub const SPRINT_FLAG_SUPPRESS_FLICK: u32 = 1 << 0;
/// One-shot dash / dodge trigger requested by the dedicated Sprint / Dodge
/// button. Cleared by `override_0060f94c` once injected into KIU's
/// `ControllerState` so a single button press triggers a crisp native dash.
pub const SPRINT_FLAG_TRIGGER_DASH: u32 = 1 << 1;
/// Sprint is currently active (held in Hold mode, or toggled ON in Toggle mode).
/// When `SPRINT_FLAG_SUPPRESS_FLICK` is set and `SPRINT_FLAG_ACTIVE` is clear,
/// continuous sprint (`f_004BBF34`, `StDash`) transitions cleanly back to walking.
pub const SPRINT_FLAG_ACTIVE: u32 = 1 << 2;
/// Set by `override_0060f94c` when `SPRINT_FLAG_TRIGGER_DASH` has been injected
/// into the current 30 Hz KIU tick so all 60 Hz HID samples within that same
/// tick receive the dash trigger while the host clears it before the next tick.
pub const SPRINT_FLAG_CONSUMED: u32 = 1 << 3;
/// Suppress KIU's native Air Battle 120-degree stick-reversal barrel roll
/// detector (`fn_air_barrel_roll`: `0x004E3774` USA / `0x004E3844` EUR) so
/// normal flying strafes never trigger accidental barrel rolls.
pub const SPRINT_FLAG_AIR_SUPPRESS_ROLL: u32 = 1 << 4;
/// One-shot Air Battle barrel roll trigger requested by the Sprint / Dodge
/// binding while `air_manual_barrel_roll` is enabled. Rolls Pit in the
/// direction currently held on the Circle Pad / WASD.
pub const SPRINT_FLAG_AIR_TRIGGER_ROLL: u32 = 1 << 5;
/// Set by `override_004e3774` once `SPRINT_FLAG_AIR_TRIGGER_ROLL` has been
/// written into `[roll_state + 0x18]` so the host stops re-sending the trigger
/// immediately and a single button press never double-rolls.
pub const SPRINT_FLAG_AIR_ROLL_CONSUMED: u32 = 1 << 6;
/// One-shot Dedicated Tap Dodge trigger for Land Battles (`override_0060f94c` /
/// `override_004bbf34`). Works in both Classic and Dedicated Sprint modes: triggers
/// KIU's native dash/dodge flick in the held movement direction (or backward when
/// neutral), breaking out of continuous `StDash` sprint if Pit is already sprinting.
pub const SPRINT_FLAG_TAP_DODGE: u32 = 1 << 7;
/// Set by `override_0060f94c` once Land Tap Dodge has been consumed on the current
/// game tick so a single tap never double-dodges.
pub const SPRINT_FLAG_TAP_DODGE_CONSUMED: u32 = 1 << 8;

/// Host mailbox sixth and seventh words (`HOST_MAILBOX_VADDR + 20` / `+ 24`)
/// holding direct on-foot free-camera pan deltas `(dx, dy)` in bottom-screen pixels.
///
/// Kept orthogonal to `MAILBOX + 4/8` (reticle aim delta) so independent input
/// sources (e.g., Right Stick `AlwaysOn` camera + Gyro `Box Aim` reticle) can
/// move both camera and reticle independently on the same frame.
pub const MAILBOX_FREE_CAM_DX_WORD: usize = 5;
pub const MAILBOX_FREE_CAM_DY_WORD: usize = 6;

/// Host mailbox eighth word (`HOST_MAILBOX_VADDR + 28`) carrying PC mouse hover
/// state for KIU's native menus (in-battle Pause menu, confirmation dialogs, and
/// frontend 3D touch menus).
pub const MAILBOX_MENU_HOVER_WORD: usize = 7;
/// Pointer is actively hovering over a valid 3DS bottom-screen coordinate in a menu.
pub const MENU_HOVER_FLAG_ACTIVE: u32 = 1 << 17;
/// Mouse button is currently held down (suppresses synthetic hover during clicks/drags).
pub const MENU_HOVER_FLAG_CLICKING: u32 = 1 << 18;
/// Frontend `MenuTouchController` hover dispatch is safe on the current screen
/// (cleared on Title Screen, Fiend's Cauldron dial, and during active battle).
pub const MENU_HOVER_FLAG_FRONTEND_SAFE: u32 = 1 << 19;

/// Decoded PC mouse hover payload transferred via `host_mailbox[MAILBOX_MENU_HOVER_WORD]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MenuHoverMailbox {
    /// Bottom-screen X coordinate (`0..=319`).
    pub x: u16,
    /// Bottom-screen Y coordinate (`0..=239`).
    pub y: u16,
    /// Pointer is actively hovering over a valid menu coordinate.
    pub active: bool,
    /// Mouse button is currently held down.
    pub clicking: bool,
    /// Frontend `MenuTouchController` hover is allowed on the current screen.
    pub frontend_safe: bool,
    /// Monotonic movement sequence (`1..=63`, `0` when inactive). Incremented
    /// strictly on actual pointer motion so a stationary cursor never fights
    /// keyboard or gamepad menu navigation.
    pub seq: u8,
}

/// Packs a [`MenuHoverMailbox`] into the 32-bit `host_mailbox[7]` word.
#[inline]
pub const fn pack_menu_hover(hover: MenuHoverMailbox) -> u32 {
    if !hover.active {
        return 0;
    }
    let x = if hover.x > 319 { 319 } else { hover.x } as u32;
    let y = if hover.y > 239 { 239 } else { hover.y } as u32;
    let seq = (hover.seq as u32) & 0x3F;
    let mut word = x | (y << 9) | MENU_HOVER_FLAG_ACTIVE | (seq << 24);
    if hover.clicking {
        word |= MENU_HOVER_FLAG_CLICKING;
    }
    if hover.frontend_safe {
        word |= MENU_HOVER_FLAG_FRONTEND_SAFE;
    }
    word
}

/// Unpacks a 32-bit `host_mailbox[7]` word into a [`MenuHoverMailbox`].
#[inline]
pub const fn unpack_menu_hover(word: u32) -> MenuHoverMailbox {
    let active = (word & MENU_HOVER_FLAG_ACTIVE) != 0;
    if !active {
        return MenuHoverMailbox {
            x: 0,
            y: 0,
            active: false,
            clicking: false,
            frontend_safe: false,
            seq: 0,
        };
    }
    let raw_x = (word & 0x1FF) as u16;
    let raw_y = ((word >> 9) & 0xFF) as u16;
    MenuHoverMailbox {
        x: if raw_x > 319 { 319 } else { raw_x },
        y: if raw_y > 239 { 239 } else { raw_y },
        active: true,
        clicking: (word & MENU_HOVER_FLAG_CLICKING) != 0,
        frontend_safe: (word & MENU_HOVER_FLAG_FRONTEND_SAFE) != 0,
        seq: ((word >> 24) & 0x3F) as u8,
    }
}

/// Returns `true` when KIU's frontend `MenuTouchController` hover highlighting
/// is safe on the given screen layout.
///
/// Explicitly excludes the Title Screen, Fiend's Cauldron (where touching grabs
/// the intensity dial), and active battle (`TopOnly`), while enabling hover on
/// File Select, Mode Select, Solo Hub, Chapter Select, Weapon Select, Fusion,
/// and standard menu screens (`LargeTop` — Options, Records, Offering, Vault, etc.).
#[inline]
pub const fn menu_hover_frontend_safe(layout: ScreenLayout, on_title: bool) -> bool {
    if on_title {
        return false;
    }
    !matches!(
        layout,
        ScreenLayout::TopOnly | ScreenLayout::FiendsCauldron | ScreenLayout::Pause
    )
}

/// Active `.bss` address shift for KIU globals in `0x00D4_9DE4..0x00DC_5000`
/// (`0` for USA/EUR, `-0x68` for JPN). Set when a KIU ROM boots via
/// [`set_kiu_bss_shift_for_program`].
static KIU_BSS_SHIFT: AtomicI32 = AtomicI32::new(0);

/// Configures the active KIU `.bss` global offset shift for the booted title ID
/// (`-0x68` for JPN `0004000000030000`, `0` for USA/EUR).
pub fn set_kiu_bss_shift_for_program(program_id: u64) {
    let shift = if program_id == KIU_JPN_PROGRAM_ID {
        -0x68
    } else {
        0
    };
    KIU_BSS_SHIFT.store(shift, Ordering::Relaxed);
}

/// Translates a USA/EUR `.bss` address in `0x00D4_9DE4..0x00DC_5000` to the
/// active region's address (shifted by `-0x68` on JPN).
#[inline]
pub(crate) fn kiu_bss(usa_addr: u32) -> u32 {
    usa_addr.wrapping_add_signed(KIU_BSS_SHIFT.load(Ordering::Relaxed))
}

/// Returns `true` when KIU's native Moflex movie player (`0x00D4_9450`, unshifted across
/// USA/EUR/JPN) is actively decoding a video (`dec_state in 1..=3`, not stopping).
pub fn read_guest_movie_active(memory: &mut Memory) -> bool {
    let valid_ptr = |p: u32| (0x0010_0000..0x2000_0000).contains(&p) && (p & 3) == 0;
    let owner = memory.peek32(0x00D4_9450);
    if !valid_ptr(owner) || (memory.peek32(owner.wrapping_add(0x14)) & 0xFF) != 0 {
        return false;
    }
    let decoder = memory.peek32(owner);
    if !valid_ptr(decoder) {
        return false;
    }
    let dec_state = (memory.peek32(decoder.wrapping_add(0xEC)) & 0xFF) as u8;
    (1..=3).contains(&dec_state)
}

/// Reads KIU in-battle PauseMenu state from guest RAM.
///
/// Addresses (`0x00D6_36C0` shifted by [`kiu_bss`], plus `0x00EE_3158` and
/// `0x00EE_31D8` which are unshifted across USA, EUR, and JPN).
///
/// Returns `Some(sub)` strictly while the in-battle Pause menu is open
/// (`InfoManager+0xC0` bit 16):
/// - `1, 2, 4` = Main Pause
/// - `3` = Quit Confirmation modal
/// - `5, 6, 7` = Options / Controls / Volume
/// - `9` = Remove Display (photo mode, `info_btl + 0x243C` bit 30)
pub fn read_guest_pause_state(memory: &mut Memory) -> Option<u8> {
    if (memory.peek32(kiu_bss(0x00D6_36C0)) & 1) == 0 {
        return None;
    }
    if (memory.peek32(0x00EE_3158) & 0x0001_0000) == 0 {
        return None;
    }
    let info_btl = memory.peek32(0x00EE_31D8);
    if (0x0800_0000..0x1800_0000).contains(&info_btl) && (info_btl & 3) == 0 {
        let flags = memory.peek32(info_btl + 0x243C);
        let sub = memory.peek32(info_btl + 0x2440);
        if (flags & 0x4000_0000) != 0 && sub <= 2 {
            return Some(9);
        }
        if (1..=7).contains(&sub) {
            return Some(sub as u8);
        }
    }
    Some(2)
}

/// Presenter pause sub-state value indicating the user hid the composited pause
/// bottom screen (`H` key on PC) to inspect the unobstructed 16:9 top screen.
pub const PAUSE_SUB_HIDDEN: u8 = 10;

/// Sub-states for `ScreenLayout::UnifiedMenu` (`present_hub.frag` `layout_kind == 7`).
/// - `0`: Split Stage (full-bleed blurred 16:9 atmospheric backdrop + aligned 16:9 Top Showcase
///   on the left and 4:3 Interactive Bottom Deck on the right — zero obstruction).
/// - `1`: Focus Overlay (full-bleed 16:9 Top Screen + centered gilded `240x180` Bottom Card
///   leaving KIU's bottom description bar visible).
/// - `2`: Peek Top (`H` key — unobstructed full-bleed 16:9 Top Screen).
pub const UNIFIED_SUB_SPLIT: u8 = 0;
pub const UNIFIED_SUB_OVERLAY: u8 = 1;
pub const UNIFIED_SUB_PEEK_TOP: u8 = 2;

/// `ScreenLayout::UnifiedMenu` Split Stage bottom-deck rectangle in `426.66666 x 240` space.
pub const UNIFIED_SPLIT_BOT_X: f32 = 239.5;
pub const UNIFIED_SPLIT_BOT_Y: f32 = 51.3;
pub const UNIFIED_SPLIT_BOT_W: f32 = 183.2;
pub const UNIFIED_SPLIT_BOT_H: f32 = 137.4;

/// `ScreenLayout::UnifiedMenu` Focus Overlay bottom-card rectangle in `426.66666 x 240` space.
pub const UNIFIED_OVERLAY_BOT_X: f32 = (426.66666 - 236.0) * 0.5;
pub const UNIFIED_OVERLAY_BOT_Y: f32 = 22.0;
pub const UNIFIED_OVERLAY_BOT_W: f32 = 236.0;
pub const UNIFIED_OVERLAY_BOT_H: f32 = 177.0;

/// Sub-states for `ScreenLayout::Together` (`present_hub.frag` `layout_kind == 5`).
pub const TOGETHER_SUB_ROOT: u8 = 0;
pub const TOGETHER_SUB_CONN_LIST: u8 = 1;
pub const TOGETHER_SUB_MODE_SELECT: u8 = 2;
pub const TOGETHER_SUB_LOBBY: u8 = 3;
pub const TOGETHER_SUB_GEAR_SETS: u8 = 4;
pub const TOGETHER_SUB_PLAYERS: u8 = 5;
pub const TOGETHER_SUB_RULES: u8 = 6;
pub const TOGETHER_SUB_PRACTICE: u8 = 7;
pub const TOGETHER_SUB_PODIUM: u8 = 8;
pub const TOGETHER_SUB_BONUS: u8 = 9;
pub const TOGETHER_SUB_MATCH_HUD: u8 = 10;
pub const TOGETHER_SUB_STANDINGS: u8 = 11;

/// Global `.bss` pointer to KIU's `OnlineManager` singleton (USA/EUR base; `-0x68` on JPN).
pub const KIU_ONLINE_MGR_GLOBAL: u32 = 0x00D6_35C0;
/// `OnlineManager::initialized` (`u8`, `1` while Together Mode is active, `0` on shutdown).
pub(crate) const KIU_ONLINE_MGR_INIT_OFFSET: u32 = 0xB0;
/// Global `.bss` pointer to KIU's `SceneManager` singleton (USA/EUR base; `-0x68` on JPN).
pub const KIU_SCENE_MGR_GLOBAL: u32 = 0x00D6_3608;
/// `SceneManager::active_flow` (`StageFlow*` / `MenuFlow*` heap pointer, `0` during scene loads).
const KIU_SCENE_MGR_FLOW_OFFSET: u32 = 0x64;
/// Global `.bss` pointer to KIU's `GameInfo` / `GameStageMgr` singleton (USA/EUR base; `-0x68` on JPN).
pub const KIU_GAME_STAGE_MGR_GLOBAL: u32 = 0x00D6_36B4;

/// Active scene flow controller kind read from KIU's `SceneManager` (`[[kiu_bss(0x00D6_3608)] + 0x64]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestFlowKind {
    /// One of KIU's 8 battle/stage scenes (`Stage`, `ShootStage`, `TryStage`,
    /// `BossBattleStage`, `ReverseTrialStage`, `MatchingStage`, `HowToPlayStage*`).
    Stage,
    /// One of KIU's 57 menu scenes (`Title`, `FileSelect`, `ModeSelect`, `SoloHub`,
    /// `ChapterSelect`, `FiendsCauldron`, `Continue` Game Over, `Results`, `Vault`, `Options`, etc.).
    Menu,
    /// `SceneManager` is initialized, but `active_flow == 0` (mid-stage loading / scene handoff).
    Transition,
}

/// Reads KIU's active scene flow controller kind from guest RAM (region-independent across
/// USA, EUR, and JPN via [`kiu_bss`] and `StageFlow` vs `MenuFlow` vtable signatures).
///
/// Returns `None` when `SceneManager` is not yet initialized (e.g. boot or synthetic unit tests).
pub fn read_guest_flow_kind(memory: &mut Memory) -> Option<GuestFlowKind> {
    const ARM_BX_LR: u32 = 0xE12F_FF1E;
    let valid_ptr = |p: u32| (0x00D0_0000..0x2000_0000).contains(&p) && (p & 3) == 0;
    let valid_code = |p: u32| (0x0010_0000..0x00D0_0000).contains(&p) && (p & 3) == 0;

    let scene_mgr = memory.peek32(kiu_bss(KIU_SCENE_MGR_GLOBAL));
    if !valid_ptr(scene_mgr) {
        return None;
    }
    let flow = memory.peek32(scene_mgr + KIU_SCENE_MGR_FLOW_OFFSET);
    if flow == 0 {
        return Some(GuestFlowKind::Transition);
    }
    if !valid_ptr(flow) {
        return None;
    }
    let vtable = memory.peek32(flow);
    if !valid_code(vtable) {
        return None;
    }
    // `StageFlow` vtable (`0x00CFC598` USA): slot +0x10 (`Tick`) is non-trivial, slot +0x18 (`OnEvent`) is `bx lr`.
    // `MenuFlow`  vtable (`0x00CFC5C0` USA): slot +0x10 (`Tick`) is `bx lr`, slot +0x18 (`OnEvent`) is non-trivial.
    let tick_fn = memory.peek32(vtable + 0x10);
    let event_fn = memory.peek32(vtable + 0x18);
    if !valid_code(tick_fn) || !valid_code(event_fn) {
        return None;
    }
    let tick_is_noop = memory.peek32(tick_fn) == ARM_BX_LR;
    let event_is_noop = memory.peek32(event_fn) == ARM_BX_LR;
    if !tick_is_noop && event_is_noop {
        Some(GuestFlowKind::Stage)
    } else if tick_is_noop && !event_is_noop {
        Some(GuestFlowKind::Menu)
    } else {
        None
    }
}
/// `GameStageMgr::stage_flags` (`u32`, cleared to `0` on every stage exit).
const KIU_GAME_STAGE_FLAGS_OFFSET: u32 = 0x3F20;
/// Bit 1: `TryStage` (Solo Practice Range / Weapon Try Out).
const KIU_STAGE_FLAG_TRY_PRACTICE: u32 = 1 << 1;
/// Bit 2: `MatchingStage` (Together Practice Range Waiting Room).
const KIU_STAGE_FLAG_MATCHING_WAIT: u32 = 1 << 2;
/// `OnlineManager::profile` (`OnlineProfile*` heap pointer, allocated at `0x64a250` and cleared at `0x64a640`).
const KIU_ONLINE_MGR_PROFILE_OFFSET: u32 = 0x168;
/// `OnlineProfile::local_player_name` (`[u16; 11]`, up to 10 UTF-16LE chars + `0x0000` at `+0xE0`).
const KIU_ONLINE_PROFILE_NAME_OFFSET: u32 = 0xCC;
/// Maximum number of UTF-16 code units in a KIU multiplayer display name.
pub const KIU_MP_NAME_MAX_CHARS: usize = 10;

/// Returns `true` strictly while KIU's `OnlineManager` singleton (`[0x00D6_35C0]`)
/// is initialized (`+0xB0 != 0`) — i.e., active inside Together Mode (`Nearby` or
/// `Far Away`, including Practice Range, Live Matches, Podium, and Post-Match).
///
/// Always `false` in Solo chapters, Solo Practice Range, and Boss Battles,
/// preventing `InfoManager` (`0x00EE_30A8 == 0x101`) from misclassifying Solo
/// 3D gameplay as Together Mode.
pub fn is_online_manager_active(memory: &mut Memory) -> bool {
    let online_mgr = memory.peek32(kiu_bss(KIU_ONLINE_MGR_GLOBAL));
    (0x00D0_0000..0x2000_0000).contains(&online_mgr)
        && (online_mgr & 3) == 0
        && (memory.peek32(online_mgr + KIU_ONLINE_MGR_INIT_OFFSET) & 0xFF) != 0
}

/// Encodes a multiplayer nickname into KIU's 22-byte UTF-16LE name buffer
/// (up to 10 UTF-16 code units followed by a `0x0000` null terminator, zero-padded).
///
/// Returns `None` when `nickname` is empty/whitespace so the caller falls back
/// to the save file's original profile name.
pub fn encode_mp_name_utf16le(nickname: &str) -> Option<[u8; 22]> {
    let trimmed = nickname.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut out = [0u8; 22];
    let mut units = 0usize;
    let mut buf = [0u16; 2];
    for ch in trimmed.chars() {
        let encoded = ch.encode_utf16(&mut buf);
        if units + encoded.len() > KIU_MP_NAME_MAX_CHARS {
            break;
        }
        for u in encoded.iter().copied() {
            let [lo, hi] = u.to_le_bytes();
            out[units * 2] = lo;
            out[units * 2 + 1] = hi;
            units += 1;
        }
    }
    if units == 0 {
        return None;
    }
    Some(out)
}

/// Reads KIU's active Together / Multiplayer menu, Practice Range, Live Match HUD,
/// or Post-Match Results state from guest RAM.
///
/// Prefers KIU's live `MenuManager` (`[[0x00E6_F98C] + 0x0C] + 0x72C`) when valid so
/// background archive preloading (`0x00E6_CECC`, which changes ~14 frames early during
/// fade-out) never desyncs or flashes `LargeTop`, while checking `InfoManager`
/// (`0x00EE_30A8 == 0x101`, `0x00EE_3158`, `0x00EE_3170`, `0x00EE_31D8`, `0x00EE_3288`)
/// for live 3D multiplayer gameplay/podium, `MenuOnlineRsltte::state` (`+0x760` /
/// `0x00EE_3028`) for Mystery Bonus vs Final Standings, and falling back to
/// `0x00E6_CEB4` / `0x00E6_CECC` for synthetic unit tests.
pub fn read_guest_together_state(memory: &mut Memory) -> Option<u8> {
    let valid_heap = |p: u32| (0x0800_0000..0x2000_0000).contains(&p) && (p & 3) == 0;
    let scene_ptr = memory.peek32(0x00E6_F98C);
    let scene_valid = valid_heap(scene_ptr);
    let tag_lo = memory.peek32(0x00E6_CEB4);
    let tag_hi = memory.peek32(0x00E6_CEB8);
    let has_menu_tag = (tag_lo >> 24) == (b'_' as u32) && tag_hi == u32::from_le_bytes(*b"m/dl");

    let mp_engine = memory.peek32(0x00EE_30A8);
    if mp_engine == 0x101 && is_online_manager_active(memory) && (scene_valid || has_menu_tag) {
        let info_flags = memory.peek32(0x00EE_3158);
        let stage_mgr = memory.peek32(kiu_bss(KIU_GAME_STAGE_MGR_GLOBAL));
        if (0x00D0_0000..0x2000_0000).contains(&stage_mgr) && (stage_mgr & 3) == 0 {
            let stage_flags = memory.peek32(stage_mgr + KIU_GAME_STAGE_FLAGS_OFFSET);
            if (stage_flags & KIU_STAGE_FLAG_MATCHING_WAIT) != 0 {
                // Together Practice Range Waiting Room (`MatchingStage::OnEnter` sets bit 2).
                // Must win even when >1 player is in the room (`0x00EE_3288 != 0`).
                return Some(TOGETHER_SUB_PRACTICE);
            }
            if (stage_flags & KIU_STAGE_FLAG_TRY_PRACTICE) != 0 {
                return None;
            }
            return if (info_flags & 0x0002_0000) != 0 {
                let p_obj = memory.peek32(0x00EE_3170);
                let p_obj_ready = valid_heap(p_obj) && (memory.peek32(p_obj) & 1) != 0;
                let info_battle = memory.peek32(0x00EE_31D8);
                let battle_podium_ready = valid_heap(info_battle)
                    && (memory.peek32(info_battle + 0x31B8) & 0x0001_0000) != 0;
                if p_obj_ready || battle_podium_ready {
                    Some(TOGETHER_SUB_PODIUM)
                } else {
                    Some(TOGETHER_SUB_MATCH_HUD)
                }
            } else {
                Some(TOGETHER_SUB_MATCH_HUD)
            };
        }

        let match_active = memory.peek32(0x00EE_3288);
        return if (info_flags & 0x0002_0000) != 0 {
            // Stay in live Match HUD during Phase A (`"GAME!"` / `"TIME UP"`), and only
            // switch to Phase B (Victory Podium + Hearts, sub 8) once the podium/hearts
            // UI object (`0x00EE_3170` bit 0) or `info_battle+0x31B8` bit 16 is active.
            let p_obj = memory.peek32(0x00EE_3170);
            let p_obj_ready = valid_heap(p_obj) && (memory.peek32(p_obj) & 1) != 0;
            let info_battle = memory.peek32(0x00EE_31D8);
            let battle_podium_ready = valid_heap(info_battle)
                && (memory.peek32(info_battle + 0x31B8) & 0x0001_0000) != 0;
            if p_obj_ready || battle_podium_ready {
                Some(TOGETHER_SUB_PODIUM)
            } else {
                Some(TOGETHER_SUB_MATCH_HUD)
            }
        } else if match_active != 0 {
            Some(TOGETHER_SUB_MATCH_HUD)
        } else {
            Some(TOGETHER_SUB_PRACTICE)
        };
    }

    // Any active 3D stage or scene transition where `OnlineManager` is inactive is a Solo
    // scene (Chapter, Solo Practice Range, Solo Boss Battles, or mid-stage load). Never
    // fall through to stale `MenuManager` or `.bss` archive IDs, which would otherwise
    // flash/overlay the Together bottom screen and drop Native 60 FPS back to 30 FPS.
    if matches!(
        read_guest_flow_kind(memory),
        Some(GuestFlowKind::Stage | GuestFlowKind::Transition)
    ) {
        return None;
    }

    if scene_valid {
        let menu_ptr = memory.peek32(scene_ptr + 0x0C);
        if valid_heap(menu_ptr) {
            let active_id = (memory.peek32(menu_ptr + 0x72C) & 0xFF) as u8;
            return match active_id {
                15 => Some(TOGETHER_SUB_ROOT),
                55 => Some(TOGETHER_SUB_CONN_LIST),
                27 | 28 => Some(TOGETHER_SUB_MODE_SELECT),
                31 => Some(TOGETHER_SUB_RULES),
                32 => {
                    if memory.peek32(kiu_bss(0x00DB_7B40)) != 0 {
                        Some(TOGETHER_SUB_LOBBY)
                    } else {
                        Some(TOGETHER_SUB_GEAR_SETS)
                    }
                }
                33 => Some(TOGETHER_SUB_PLAYERS),
                34 => {
                    // Disambiguate Phase C (Mystery Bonus, sub 9) vs Phase D (Final Standings +
                    // EXIT / BATTLE AGAIN, sub 11) inside `MenuOnlineRsltte` (`340_m/dl`).
                    let rslt_state = memory.peek32(menu_ptr + 0x760);
                    if rslt_state < 22 {
                        Some(TOGETHER_SUB_BONUS)
                    } else {
                        Some(TOGETHER_SUB_STANDINGS)
                    }
                }
                _ => None,
            };
        }
        return None;
    }

    // Backwards-compatible fallback when only `0x00E6_CEB4` / `0x00E6_CECC` are populated.
    if !has_menu_tag {
        return None;
    }
    let menu_id = memory.peek32(0x00E6_CECC);
    match menu_id {
        15 | 27 => Some(TOGETHER_SUB_ROOT),
        28 | 55 => Some(TOGETHER_SUB_CONN_LIST),
        31 => Some(TOGETHER_SUB_RULES),
        32 => Some(TOGETHER_SUB_MODE_SELECT),
        33 => Some(TOGETHER_SUB_PLAYERS),
        34 => {
            if memory.peek32(0x00EE_3028) == 0xFFFF_FFFF {
                Some(TOGETHER_SUB_STANDINGS)
            } else {
                Some(TOGETHER_SUB_BONUS)
            }
        }
        43 => {
            if memory.peek32(kiu_bss(0x00DB_7B40)) != 0 {
                Some(TOGETHER_SUB_LOBBY)
            } else {
                Some(TOGETHER_SUB_GEAR_SETS)
            }
        }
        _ => None,
    }
}

/// Maps a pointer/touch position `(x, y)` in host window pixels `(win_w x win_h)`
/// onto KIU's 3DS bottom screen (`320 x 240`) for `ScreenLayout::Together`,
/// inverting `present_hub.frag` (`layout_kind == 6`) for each sub-state `0..=11`.
#[allow(clippy::too_many_arguments)]
pub fn touch_on_bottom_together(
    win_w: u32,
    win_h: u32,
    top_width: f32,
    integer: bool,
    sub: u8,
    modal: bool,
    drawer: bool,
    x: f32,
    y: f32,
) -> Option<(u16, u16)> {
    let (_, bottom_vp) = zakuro_gpu::layout(win_w, win_h, ScreenLayout::Together, top_width, integer);
    let bottom = bottom_vp?;
    let u = (x - bottom.x) / bottom.width;
    let v = (y - bottom.y) / bottom.height;
    if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
        return None;
    }
    let wx = u * 426.66666;
    let wy = v * 240.0;
    let map_rect = |dst: [f32; 4], src: [f32; 4]| -> Option<(u16, u16)> {
        if wx >= dst[0] && wx <= dst[2] && wy >= dst[1] && wy <= dst[3] {
            let lx = ((wx - dst[0]) / (dst[2] - dst[0])).clamp(0.0, 1.0);
            let ly = ((wy - dst[1]) / (dst[3] - dst[1])).clamp(0.0, 1.0);
            let bx = (src[0] + lx * (src[2] - src[0])).clamp(0.0, 319.0) as u16;
            let by = (src[1] + ly * (src[3] - src[1])).clamp(0.0, 239.0) as u16;
            Some((bx, by))
        } else {
            None
        }
    };
    let map_affine = |dst: [f32; 4], dst_origin: [f32; 2], src_origin: [f32; 2], scale: f32| -> Option<(u16, u16)> {
        if wx >= dst[0] && wx <= dst[2] && wy >= dst[1] && wy <= dst[3] {
            let bx = (src_origin[0] + (wx - dst_origin[0]) / scale).round().clamp(0.0, 319.0) as u16;
            let by = (src_origin[1] + (wy - dst_origin[1]) / scale).round().clamp(0.0, 239.0) as u16;
            Some((bx, by))
        } else {
            None
        }
    };
    if modal && (sub <= TOGETHER_SUB_RULES || sub == TOGETHER_SUB_STANDINGS) {
        // When a centered Yes/No/OK modal dialog is active ("Join room?", "Close room?",
        // "Exit?", "Battle again?", etc.), map exclusively onto the centered 256x192 modal
        // card so hidden underlying cards cannot hijack clicks on YES/OK buttons.
        return map_rect([85.33333, 24.0, 341.33333, 216.0], [0.0, 0.0, 320.0, 240.0]);
    }
    match sub {
        TOGETHER_SUB_ROOT => map_affine([295.0, 0.0, 426.66666, 25.0], [296.0, 2.0], [146.0, 0.0], 0.72)
            .or_else(|| map_affine([214.0, 38.0, 420.0, 184.0], [216.0, 40.0], [3.4, 18.1], 0.64))
            .or_else(|| map_affine([6.0, 172.0, 46.0, 207.0], [8.0, 174.0], [3.2, 197.9], 0.75)),
        TOGETHER_SUB_CONN_LIST => map_rect([208.0, 46.0, 418.0, 174.0], [0.0, 0.0, 320.0, 195.0])
            .or_else(|| map_rect([7.0, 186.0, 42.0, 212.0], [0.0, 198.0, 55.0, 240.0]))
            .or_else(|| map_rect([395.0, 178.0, 417.0, 204.0], [280.0, 198.0, 320.0, 240.0])),
        TOGETHER_SUB_MODE_SELECT => map_affine([70.0, 142.0, 218.0, 207.0], [148.0, 175.0], [161.0, 64.0], 0.47)
            .or_else(|| map_affine([222.0, 146.0, 354.0, 206.0], [278.0, 176.0], [161.0, 178.0], 0.47))
            .or_else(|| map_affine([6.0, 172.0, 46.0, 207.0], [8.0, 174.0], [3.2, 197.9], 0.75)),
        TOGETHER_SUB_LOBBY if drawer => map_affine([6.0, 176.0, 46.0, 212.0], [8.0, 178.0], [3.2, 197.9], 0.75)
            .or_else(|| map_affine([60.0, 115.0, 366.66666, 216.0], [213.33333, 116.2], [160.0, 2.4], 0.43)),
        TOGETHER_SUB_LOBBY => map_affine([200.0, 0.0, 426.66666, 25.0], [201.0, 2.0], [0.0, 0.0], 0.70)
            .or_else(|| map_affine([200.0, 25.0, 340.0, 49.0], [201.0, 26.0], [0.0, 34.0], 0.70))
            .or_else(|| map_affine([60.0, 118.0, 366.66666, 171.0], [213.33333, 144.5], [160.0, 120.5], 0.52))
            .or_else(|| map_affine([120.0, 172.0, 164.0, 215.0], [122.0, 173.5], [3.2, 165.1], 0.54))
            .or_else(|| map_affine([170.0, 173.0, 307.0, 214.0], [172.0, 175.0], [98.1, 176.0], 0.60)),
        TOGETHER_SUB_GEAR_SETS if drawer => map_affine([6.0, 176.0, 46.0, 212.0], [8.0, 178.0], [3.2, 197.9], 0.75)
            .or_else(|| map_affine([58.0, 106.0, 368.66666, 216.0], [213.33333, 107.0], [160.0, 2.4], 0.47)),
        TOGETHER_SUB_GEAR_SETS => map_affine([58.0, 120.0, 368.66666, 202.0], [213.33333, 161.0], [160.0, 120.5], 0.80)
            .or_else(|| map_affine([6.0, 176.0, 46.0, 212.0], [8.0, 178.0], [3.2, 197.9], 0.75)),
        TOGETHER_SUB_PLAYERS => map_rect([208.0, 46.0, 419.0, 179.0], [0.0, 4.0, 320.0, 205.0])
            .or_else(|| map_rect([276.8, 184.0, 419.0, 206.0], [124.0, 209.0, 320.0, 240.0]))
            .or_else(|| map_rect([7.0, 160.0, 39.0, 183.0], [0.0, 207.0, 48.0, 240.0])),
        TOGETHER_SUB_RULES => map_affine([201.0, 12.0, 422.0, 153.0], [203.0, 14.0], [13.0, 0.0], 0.74)
            .or_else(|| map_affine([292.0, 160.0, 418.0, 202.0], [294.0, 162.0], [140.0, 185.0], 0.68))
            .or_else(|| map_affine([6.0, 172.0, 46.0, 207.0], [8.0, 174.0], [3.2, 197.9], 0.75)),
        TOGETHER_SUB_PRACTICE => map_rect([298.0, 3.3, 359.0, 22.0], [33.0, 0.0, 127.0, 29.0])
            .or_else(|| map_rect([142.0, 206.0, 242.0, 238.5], [0.0, 196.0, 136.0, 240.0])),
        TOGETHER_SUB_PODIUM => None,
        TOGETHER_SUB_BONUS => map_rect([230.0, 134.0, 412.0, 182.5], [10.0, 160.0, 310.0, 240.0]),
        TOGETHER_SUB_MATCH_HUD => map_rect([348.8, 203.0, 420.0, 235.0], [43.5, 198.0, 137.0, 240.0]),
        TOGETHER_SUB_STANDINGS => map_affine([222.0, 39.0, 414.0, 162.0], [224.0, 40.0], [8.0, 2.0], 0.62)
            .or_else(|| map_affine([222.0, 167.0, 414.0, 196.0], [318.25, 171.0], [160.0, 205.0], 0.64)),
        _ => map_rect([85.33333, 24.0, 341.33333, 216.0], [0.0, 0.0, 320.0, 240.0]),
    }
    .or_else(|| {
        // Fallback into centered 256x192 modal box when clicking centered Yes/No/OK dialogs.
        (sub <= TOGETHER_SUB_RULES || sub == TOGETHER_SUB_STANDINGS)
            .then(|| map_rect([85.33333, 24.0, 341.33333, 216.0], [0.0, 0.0, 320.0, 240.0]))
            .flatten()
    })
}

/// Collapses raw guest pause sub-state IDs into the presenter's distinct card modes.
pub fn pause_sub_mode(sub: u8) -> u8 {
    match sub {
        10.. => PAUSE_SUB_HIDDEN,
        9 => 9,
        5..=7 => 5,
        _ => 2,
    }
}

/// Active KIU How-to-Play tutorial movie mode read directly from guest RAM (`GameInfo`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HowToPlayMode {
    /// Standalone How to Play launched from File Select or Mode Select (`0x4000`).
    Standalone,
    /// Mandatory first-time How to Play before Chapter 1 (`0x14000`, `HowToPlayStageToStage`).
    FirstTimeIntro,
}

/// Reads whether Kid Icarus: Uprising is currently running its How-to-Play tutorial
/// stage (`HowToPlayStage` or `HowToPlayStageToStage`) from live `GameInfo` RAM.
///
/// Reads the **live** active stage flags at `GameInfo + 0x3F20` (`[[0x00D6_36B4] + 0x3F20]`,
/// fallback `0x00EB_B778` when `0x00D6_36B4` is unpopulated) rather than the stale last-stage
/// copy at `GameInfo + 0x1F18` (`0x00EB_9770`). `HowToPlayStage::OnEnter` (`0x74d208`) sets
/// bit 14 (`0x4000`) and `HowToPlayStageToStage::OnEnter` (`0x81df38`) sets `0x14000` on
/// `+0x3F20`, and `Stage::OnExit` (`0xa3af18` / `0xa3b2e4`) zeroes `+0x3F20` back to `0`
/// immediately on exit — whereas `+0x1F18` stays stuck at `0x4000` after returning from the
/// Together Mode initial tutorial (or standalone How-to-Play), which previously caused `Escape`
/// in Together menus to arm the 240-frame `START` skip-pulse generator and auto-confirm every
/// submenu straight into a match.
///
/// Also returns `None` unconditionally while any Together Mode screen is active.
pub fn read_guest_how_to_play(memory: &mut Memory) -> Option<HowToPlayMode> {
    if (memory.peek32(kiu_bss(0x00D6_36B8)) & 1) == 0 {
        return None;
    }
    if read_guest_together_state(memory).is_some() {
        return None;
    }
    let stage_mgr = memory.peek32(kiu_bss(KIU_GAME_STAGE_MGR_GLOBAL));
    let flags_addr = if (0x00D0_0000..0x2000_0000).contains(&stage_mgr) && (stage_mgr & 3) == 0 {
        stage_mgr + KIU_GAME_STAGE_FLAGS_OFFSET
    } else {
        0x00EB_B778
    };
    let flags = memory.peek32(flags_addr);
    if (flags & 0x0000_4000) == 0 {
        return None;
    }
    if (flags & 0x0001_0000) != 0 {
        Some(HowToPlayMode::FirstTimeIntro)
    } else {
        Some(HowToPlayMode::Standalone)
    }
}

/// Dev-only helper: steps forward (`delta = +1`) or backward (`delta = -1`) through
/// the active solo chapter's segment sequence (Air ↔ Land ↔ Boss) using Sora's
/// built-in `StageFlow::Update` (`0x00A3B2FC` USA) transition codes `8` (`+1`) and
/// `9` (`-1`) on `StageManager + 0xE8` (`*[kiu_bss(0x00D6_35E0)] + 0xE8`).
///
/// Strictly excluded from release/dist builds (`#[cfg(any(debug_assertions, feature = "dev-tools"))]`).
#[cfg(any(debug_assertions, feature = "dev-tools"))]
pub fn debug_step_chapter_segment(memory: &mut Memory, delta: i8) -> Result<String, &'static str> {
    /// Global `.bss` pointer to KIU's `StageManager` singleton (USA/EUR base; `-0x68` on JPN).
    const KIU_STAGE_MANAGER_GLOBAL: u32 = 0x00D6_35E0;
    /// `StageManager::exit_request` (`i8`, `-1` during play; `8` = next segment, `9` = prev segment).
    const KIU_STAGE_EXIT_REQUEST_OFFSET: u32 = 0xE8;
    /// Current stage descriptor inside `GameInfo`:
    /// `+0x1EFC`: `chapter_id: i8`, `+0x1EFD`: `stage_type: i8` (`0` = Air, `1` = Land/Boss),
    /// `+0x1F00`: `stage_id: i32` (`-1` = normal Air/Land, `0..` = Boss/sub), `+0x1F04`: `area_id: u32`.
    const KIU_GAME_INFO_CUR_STAGE_OFFSET: u32 = 0x1EFC;
    /// Special non-chapter stage flags in `GameInfo + 0x3F20`:
    /// TryStage (`1<<1`), MatchingStage (`1<<2`), ReverseTrial (`1<<4`),
    /// BossBattleStage (`1<<9`), HowToPlay (`1<<14` | `1<<16`).
    const KIU_NON_CHAPTER_STAGE_FLAGS: u32 =
        (1 << 1) | (1 << 2) | (1 << 4) | (1 << 9) | (1 << 14) | (1 << 16);

    #[derive(Clone, Copy, PartialEq, Eq)]
    struct Seg(i8, i32, u32); // (stage_type: 0=Air/1=Land, stage_id, area_id)

    const STD: &[Seg] = &[Seg(0, -1, 0), Seg(1, -1, 0), Seg(1, 0, 0)];
    const CH09: &[Seg] = &[
        Seg(0, -1, 0),
        Seg(1, 4, 0),
        Seg(1, 0, 0),
        Seg(1, 1, 0),
        Seg(1, 2, 0),
        Seg(1, -1, 0),
        Seg(0, 0, 0),
    ];
    const CH18: &[Seg] = &[Seg(1, -1, 0), Seg(1, 0, 0), Seg(0, -1, 0)];
    const CH19: &[Seg] = &[Seg(0, -1, 0), Seg(1, -1, 0), Seg(1, -1, 1), Seg(1, 0, 0)];
    const CH21: &[Seg] = &[
        Seg(0, -1, 0),
        Seg(1, -1, 0),
        Seg(1, -1, 1),
        Seg(1, 0, 0),
        Seg(0, -1, 1),
    ];
    const CH22: &[Seg] = &[Seg(0, -1, 0), Seg(0, -1, 1), Seg(1, 0, 0)];
    const CH24: &[Seg] = &[
        Seg(0, -1, 0),
        Seg(1, -1, 0),
        Seg(1, 0, 0),
        Seg(1, 1, 0),
        Seg(1, 2, 0),
        Seg(1, 3, 0),
        Seg(1, 4, 0),
    ];
    const CH25: &[Seg] = &[
        Seg(0, -1, 0),
        Seg(0, -1, 1),
        Seg(0, -1, 2),
        Seg(0, -1, 3),
        Seg(0, -1, 4),
    ];

    fn seg_label(s: Seg) -> String {
        match (s.0, s.1, s.2) {
            (0, -1, 0) => "Air".to_string(),
            (0, -1, a) => format!("Air {}", a + 1),
            (0, id, _) => format!("Air Boss {}", id + 1),
            (1, -1, 0) => "Land".to_string(),
            (1, -1, a) => format!("Land {}", a + 1),
            (1, 0, _) => "Boss".to_string(),
            (1, id, _) => format!("Boss {}", id + 1),
            _ => format!("Stage({}/{}/{})", s.0, s.1, s.2),
        }
    }

    if delta != 1 && delta != -1 {
        return Err("invalid segment delta");
    }
    if is_online_manager_active(memory) || read_guest_together_state(memory).is_some() {
        return Err("disabled in multiplayer");
    }

    let valid_ptr = |p: u32| (0x00D0_0000..0x2000_0000).contains(&p) && (p & 3) == 0;
    let stage_mgr = memory.peek32(kiu_bss(KIU_STAGE_MANAGER_GLOBAL));
    let game_info = memory.peek32(kiu_bss(KIU_GAME_STAGE_MGR_GLOBAL));
    if !valid_ptr(stage_mgr) || !valid_ptr(game_info) {
        return Err("not in an active chapter");
    }

    let stage_flags = memory.peek32(game_info + KIU_GAME_STAGE_FLAGS_OFFSET);
    if (stage_flags & KIU_NON_CHAPTER_STAGE_FLAGS) != 0 {
        return Err("only available in solo story chapters");
    }

    let cur_exit = (memory.peek32(stage_mgr + KIU_STAGE_EXIT_REQUEST_OFFSET) & 0xFF) as u8 as i8;
    if cur_exit != -1 {
        return Err("stage transition already in progress");
    }

    let ch_and_type = memory.peek32(game_info + KIU_GAME_INFO_CUR_STAGE_OFFSET);
    let ch = (ch_and_type & 0xFF) as u8 as i8;
    let stage_type = ((ch_and_type >> 8) & 0xFF) as u8 as i8;
    let stage_id = memory.peek32(game_info + KIU_GAME_INFO_CUR_STAGE_OFFSET + 4) as i32;
    let area_id = memory.peek32(game_info + KIU_GAME_INFO_CUR_STAGE_OFFSET + 8);

    if !(0..=24).contains(&ch) {
        return Err("not in a solo story chapter");
    }
    let seq: &[Seg] = match ch {
        8 => CH09,
        17 => CH18,
        18 => CH19,
        20 => CH21,
        21 => CH22,
        23 => CH24,
        24 => CH25,
        _ => STD,
    };
    let cur = Seg(stage_type, stage_id, area_id);
    let Some(idx) = seq.iter().position(|&s| s == cur) else {
        return Err("unknown chapter segment");
    };
    let next_idx = idx as isize + delta as isize;
    if next_idx < 0 {
        return Err("already at first segment of chapter");
    }
    let next_idx = next_idx as usize;
    if next_idx >= seq.len() {
        return Err("already at last segment of chapter");
    }

    // Sync next-stage PlayerInfo (`game_info + 0x2008`) exactly like KIU's normal clear path
    // (`0x00A3A7FC` -> `0x003C27CC(r0 = game_info + 0x2008, r1 = next_stage_type)`).
    // Sora's built-in `case 8`/`case 9` (`0x00A3A6B8`) updates the stage descriptor but skips
    // `0x003C27CC`, leaving Pit stuck with Air weapon archetype (`9..17`) and `stage_type = 0`
    // in Land/Boss stages (causing Pit to spawn invisible and uncontrollable).
    const KIU_NEXT_PLAYER_INFO_OFFSET: u32 = 0x2008;
    let next_seg = seq[next_idx];
    let next_stage_type = next_seg.0;
    let pinfo = game_info + KIU_NEXT_PLAYER_INFO_OFFSET;
    let fighter_id = (memory.peek32(pinfo) & 0xFFFF) as u16 as i16;
    let pinfo_w1 = memory.peek32(pinfo + 4);
    let weapon_id = ((pinfo_w1 >> 8) & 0xFF) as u8 as i8;
    if weapon_id != -1 {
        let wid = weapon_id as i32;
        let mut archetype = (((wid * 43) >> 9) - (wid >> 31)) as i8;
        if fighter_id >= 3 {
            archetype = archetype.wrapping_add(18);
        } else if next_stage_type == 0 {
            archetype = archetype.wrapping_add(9);
        }
        memory.write_bytes(pinfo + 4, &[archetype as u8]);
    }
    memory.write_bytes(pinfo + 6, &[next_stage_type as u8]);

    let exit_code: u8 = if delta > 0 { 8 } else { 9 };
    memory.write_bytes(stage_mgr + KIU_STAGE_EXIT_REQUEST_OFFSET, &[exit_code]);

    Ok(format!(
        "[DEV] Ch {}: {} -> {} ({}/{})",
        ch as i32 + 1,
        seg_label(cur),
        seg_label(next_seg),
        next_idx + 1,
        seq.len()
    ))
}

/// Maps a pointer/touch position `(x, y)` in host window pixels `(win_w x win_h)`
/// onto the 3DS bottom screen (`320 x 240`) for `ScreenLayout::NewFileProfile`.
///
/// - `profile_sub <= 1`: Profile Yes/No Confirmation (`YES`/`NO` pills on the right +
///   canonical bottom-left `Back` arrow).
/// - `profile_sub >= 2`: Framed 4:3 Birthday Entry picker (`2`) or Notice dialog (`3`)
///   positioned at `(PROFILE_CARD_X, PROFILE_CARD_Y, PROFILE_CARD_W, PROFILE_CARD_H)`.
pub fn touch_on_profile(
    win_w: u32,
    win_h: u32,
    top_width: f32,
    integer: bool,
    profile_sub: u8,
    x: f32,
    y: f32,
) -> Option<(u16, u16)> {
    let (_, bottom_vp) =
        zakuro_gpu::layout(win_w, win_h, ScreenLayout::NewFileProfile, top_width, integer);
    let bottom = bottom_vp?;
    let u = (x - bottom.x) / bottom.width;
    let v = (y - bottom.y) / bottom.height;
    if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
        return None;
    }
    let wx = u * 426.66666;
    let wy = v * 240.0;
    if profile_sub >= 2 {
        let lx = (wx - zakuro_gpu::raster::PROFILE_CARD_X) / zakuro_gpu::raster::PROFILE_CARD_W;
        let ly = (wy - zakuro_gpu::raster::PROFILE_CARD_Y) / zakuro_gpu::raster::PROFILE_CARD_H;
        if (0.0..1.0).contains(&lx) && (0.0..1.0).contains(&ly) {
            return Some((
                (lx * 320.0).round().clamp(0.0, 319.0) as u16,
                (ly * 240.0).round().clamp(0.0, 239.0) as u16,
            ));
        }
        return None;
    }
    if wx <= 56.0 && wy >= 195.0 {
        return Some((27, 219));
    }
    let bx = 160.0 + (wx - zakuro_gpu::raster::PROFILE_YN_CENTER_X) / zakuro_gpu::raster::PROFILE_YN_SCALE;
    let by = 109.0 + (wy - zakuro_gpu::raster::PROFILE_YN_CENTER_Y) / zakuro_gpu::raster::PROFILE_YN_SCALE;
    if (0.0..320.0).contains(&bx) && (0.0..240.0).contains(&by) {
        return Some((
            bx.round().clamp(0.0, 319.0) as u16,
            by.round().clamp(0.0, 239.0) as u16,
        ));
    }
    None
}

/// Maps a pointer/touch position `(x, y)` in host window pixels `(win_w x win_h)`
/// onto the 3DS bottom screen (`320 x 240`) for `ScreenLayout::UnifiedMenu`,
/// inverting `present_hub.frag` (`layout_kind == 7`) for Split (`0`), Overlay (`1`),
/// and Peek Top (`2`).
pub fn touch_on_unified(
    win_w: u32,
    win_h: u32,
    top_width: f32,
    integer: bool,
    unified_sub: u8,
    x: f32,
    y: f32,
) -> Option<(u16, u16)> {
    touch_on_unified_inner(win_w, win_h, top_width, integer, unified_sub, x, y, false)
}

/// Clamped variant of [`touch_on_unified`] used during an active mouse drag that
/// began inside the interactive card (scrollbars, Offering Heart sliders, 3D Idol
/// rotation pads) so dragging past the card rim clamps cleanly instead of dropping.
pub fn touch_on_unified_clamped(
    win_w: u32,
    win_h: u32,
    top_width: f32,
    integer: bool,
    unified_sub: u8,
    x: f32,
    y: f32,
) -> Option<(u16, u16)> {
    touch_on_unified_inner(win_w, win_h, top_width, integer, unified_sub, x, y, true)
}

#[allow(clippy::too_many_arguments)]
fn touch_on_unified_inner(
    win_w: u32,
    win_h: u32,
    top_width: f32,
    integer: bool,
    unified_sub: u8,
    x: f32,
    y: f32,
    clamp_edges: bool,
) -> Option<(u16, u16)> {
    if unified_sub >= UNIFIED_SUB_PEEK_TOP {
        return None;
    }
    let (_, bottom_vp) =
        zakuro_gpu::layout(win_w, win_h, ScreenLayout::UnifiedMenu, top_width, integer);
    let bottom = bottom_vp?;
    let u = (x - bottom.x) / bottom.width;
    let v = (y - bottom.y) / bottom.height;
    if !clamp_edges && (!(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v)) {
        return None;
    }
    let wx = u * 426.66666;
    let wy = v * 240.0;
    let (card_x0, card_y0, card_w, card_h) = if unified_sub == UNIFIED_SUB_OVERLAY {
        (
            UNIFIED_OVERLAY_BOT_X,
            UNIFIED_OVERLAY_BOT_Y,
            UNIFIED_OVERLAY_BOT_W,
            UNIFIED_OVERLAY_BOT_H,
        )
    } else {
        (
            UNIFIED_SPLIT_BOT_X,
            UNIFIED_SPLIT_BOT_Y,
            UNIFIED_SPLIT_BOT_W,
            UNIFIED_SPLIT_BOT_H,
        )
    };
    let lx = (wx - card_x0) / card_w;
    let ly = (wy - card_y0) / card_h;
    if clamp_edges || ((0.0..1.0).contains(&lx) && (0.0..1.0).contains(&ly)) {
        return Some((
            (lx.clamp(0.0, 1.0) * 320.0).clamp(0.0, 319.0) as u16,
            (ly.clamp(0.0, 1.0) * 240.0).clamp(0.0, 239.0) as u16,
        ));
    }
    None
}

/// Maps a pointer/touch position `(x, y)` in host window pixels `(win_w x win_h)`
/// onto the 3DS bottom screen (`320 x 240`), inverting each KIU 16:9 merged
/// hub shader's exact layout transform.
///
/// When `layout == ScreenLayout::TopOnly`, maps a centered 4:3 region inside
/// the top viewport onto `320 x 240` (used for touch-aim fallback and title taps).
#[allow(clippy::too_many_arguments)]
pub fn touch_on_bottom(
    win_w: u32,
    win_h: u32,
    top_width: f32,
    integer: bool,
    layout: ScreenLayout,
    weapon_sub: u8,
    pause_sub: u8,
    x: f32,
    y: f32,
) -> Option<(u16, u16)> {
    let (top_vp, bottom_vp) = zakuro_gpu::layout(win_w, win_h, layout, top_width, integer);

    if layout == ScreenLayout::NewFileProfile {
        return touch_on_profile(win_w, win_h, top_width, integer, pause_sub.max(1), x, y);
    }

    if layout == ScreenLayout::UnifiedMenu {
        return touch_on_unified(win_w, win_h, top_width, integer, pause_sub, x, y);
    }

    if layout == ScreenLayout::Pause {
        let bottom = bottom_vp?;
        let u = (x - bottom.x) / bottom.width;
        let v = (y - bottom.y) / bottom.height;
        if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
            return None;
        }
        let wx = u * 426.66666;
        let wy = v * 240.0;
        if pause_sub >= PAUSE_SUB_HIDDEN {
            return None;
        }
        if pause_sub >= 9 {
            // Remove Display photo mode: only the bottom-right `DISPLAY` tab (`bx=222..320, by=207..240`).
            let tab_x = 426.66666 - 88.0;
            let tab_y = 240.0 - 30.0;
            if wx >= tab_x && wy >= tab_y {
                let lx = ((wx - tab_x) / 88.0).clamp(0.0, 1.0);
                let ly = ((wy - tab_y) / 30.0).clamp(0.0, 1.0);
                return Some((
                    (222.0 + lx * 98.0).min(319.0) as u16,
                    (207.0 + ly * 33.0).min(239.0) as u16,
                ));
            }
            return None;
        }
        let (card_w, card_h, card_y0) = if pause_sub >= 5 {
            (224.0, 168.0, 10.0)
        } else {
            (256.0, 192.0, (240.0 - 192.0) * 0.5)
        };
        let card_x0 = (426.66666 - card_w) * 0.5;
        let lx = (wx - card_x0) / card_w;
        let ly = (wy - card_y0) / card_h;
        if (0.0..1.0).contains(&lx) && (0.0..1.0).contains(&ly) {
            let bx = (lx * 320.0).clamp(0.0, 319.0) as u16;
            let by = (ly * 240.0).clamp(0.0, 239.0) as u16;
            return Some((bx, by));
        }
        return None;
    }

    if layout == ScreenLayout::FiendsCauldron {
        if let Some(top) = top_vp {
            let u = (x - top.x) / top.width;
            let v = (y - top.y) / top.height;
            // Relocated bottom-left 16:9 Back button (140/1280, 595/720 on 720p) maps to native (16, 221).
            if (0.0..=(140.0 / 1280.0)).contains(&u) && ((595.0 / 720.0)..=1.0).contains(&v) {
                return Some((16, 221));
            }
        }
    }

    if layout == ScreenLayout::ChapterSelect {
        let bottom = bottom_vp?;
        let u = (x - bottom.x) / bottom.width;
        let v = (y - bottom.y) / bottom.height;
        if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
            return None;
        }
        const KX: f32 = zakuro_gpu::raster::CHAPTER_BOT_KX;
        let sx_buf = u * 320.0;
        let by = (4.0 + v * 234.5).clamp(0.0, 239.0);
        let bx = if by >= 194.0 {
            if sx_buf <= 34.0 {
                (3.0 + (sx_buf - 3.0) / KX).clamp(0.0, 319.0)
            } else if sx_buf >= 254.0 {
                (286.0 - (286.0 - sx_buf) / KX).clamp(0.0, 319.0)
            } else {
                let t = ((sx_buf - 44.0) / (242.0 - 44.0)).clamp(0.0, 1.0);
                80.1 + t * (243.9 - 80.1)
            }
        } else {
            (160.0 + (sx_buf - 160.0) / KX).clamp(0.0, 319.0)
        };
        return Some((bx as u16, by as u16));
    }

    if layout == ScreenLayout::ModeSelect {
        let bottom = bottom_vp?;
        let u = (x - bottom.x) / bottom.width;
        let v = (y - bottom.y) / bottom.height;
        if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
            return None;
        }
        let wx = u * 426.66666;
        let wy = v * 240.0;
        if wy >= 202.0 {
            return None;
        }
        const S: f32 = zakuro_gpu::raster::MODE_BOT_SCALE;
        const X0: f32 = zakuro_gpu::raster::MODE_BOT_X_ORIGIN;
        let bx = (wx - X0) / S;
        let by = (wy - 2.0) / S;
        if (0.0..320.0).contains(&bx) && (0.0..240.0).contains(&by) {
            return Some((bx as u16, by as u16));
        }
        return None;
    }

    if layout == ScreenLayout::SoloHub {
        let bottom = bottom_vp?;
        let u = (x - bottom.x) / bottom.width;
        let v = (y - bottom.y) / bottom.height;
        if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
            return None;
        }
        let wx = u * 426.66666;
        let wy = v * 240.0;
        const BOUNDS: [[f32; 4]; 7] = [
            [34.0, -22.0, 228.0, 145.0],  // 0: Move Out!
            [220.0, 0.0, 320.0, 78.0],    // 1: Treasure Hunt
            [0.0, 88.0, 92.0, 194.0],     // 2: Practice Range
            [195.0, 68.0, 320.0, 176.0],  // 3: Arms Altar
            [82.0, 176.0, 178.0, 232.0],  // 4: Idol Toss
            [192.0, 172.0, 320.0, 240.0], // 5: Gear
            [0.0, 194.0, 44.0, 239.0],    // 6: Back
        ];
        for ([ox, oy, dx, dy, scale], [x0, y0, x1, y1]) in
            zakuro_gpu::raster::SOLO_PERIMETER_SLOTS.into_iter().zip(BOUNDS)
        {
            let sx = ox + (wx - dx) / scale;
            let sy = oy + (wy - dy) / scale;
            if sx >= x0 && sx <= x1 && sy >= y0 && sy <= y1 {
                return Some((sx.clamp(2.0, 317.0) as u16, sy.clamp(2.0, 237.0) as u16));
            }
        }
        return None;
    }

    if layout == ScreenLayout::FileSelect {
        let bottom = bottom_vp?;
        let u = (x - bottom.x) / bottom.width;
        let v = (y - bottom.y) / bottom.height;
        if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
            return None;
        }
        let wx = u * 426.66666;
        let wy = v * 240.0;
        if wx <= 56.0 && wy >= 195.0 {
            return Some((27, 219));
        }
        if wx >= 312.0 && wy >= 192.0 {
            return Some((258, 220));
        }
        if wy < 114.0 {
            return None;
        }
        let sx = 160.0 + (wx - 213.33333) / zakuro_gpu::raster::FILE_BOT_SCALE;
        let sy = 95.0 + (wy - zakuro_gpu::raster::FILE_BOT_TOMES_Y) / zakuro_gpu::raster::FILE_BOT_SCALE;
        if (0.0..=319.0).contains(&sx) && (0.0..=239.0).contains(&sy) {
            return Some((sx as u16, sy as u16));
        }
        return None;
    }

    if layout == ScreenLayout::WeaponSelect {
        let bottom = bottom_vp?;
        let u = (x - bottom.x) / bottom.width;
        let v = (y - bottom.y) / bottom.height;
        if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
            return None;
        }
        let wx = u * 426.66666;
        let wy = v * 240.0;
        let (bot_x0, bot_s, centered) = match weapon_sub {
            2 => (0.0, 0.78, false),
            3 => (4.0, 0.78, false),
            4 => (4.0, 0.80, false),
            6 => (85.33333, 0.80, true),
            _ => (4.0, 0.77, false),
        };
        let bot_y0 = if centered {
            0.5 * (240.0 - 240.0 * bot_s)
        } else {
            240.0 - 240.0 * bot_s
        };
        let bx = (wx - bot_x0) / bot_s;
        let by = (wy - bot_y0) / bot_s;
        if !(0.0..320.0).contains(&bx) || !(0.0..240.0).contains(&by) {
            return None;
        }
        let sx = if weapon_sub == 2 {
            if bx <= 56.0 && by >= 194.0 {
                bx - 4.0
            } else {
                bx + 48.0
            }
        } else {
            bx
        };
        if (0.0..320.0).contains(&sx) {
            return Some((sx as u16, by as u16));
        }
        return None;
    }

    let (left, top, width, height) = if layout == ScreenLayout::TopOnly {
        let top = top_vp?;
        // Centered 4:3 touch area inside the top viewport (matches (160, 0, 960, 720) at 1280x720).
        let w = (top.height * (4.0 / 3.0)).min(top.width);
        let l = top.x + (top.width - w) * 0.5;
        (l, top.y, w, top.height)
    } else {
        let bottom = bottom_vp?;
        (bottom.x, bottom.y, bottom.width, bottom.height)
    };
    let (u, v) = ((x - left) / width, (y - top) / height);
    ((0.0..1.0).contains(&u) && (0.0..1.0).contains(&v)).then(|| ((u * 320.0) as u16, (v * 240.0) as u16))
}

/// Whether a pointer/touch at `(x, y)` in `(win_w x win_h)` is over the
/// Fiend's Cauldron top-bar intensity slider region.
pub fn is_touching_cauldron_slider(
    win_w: u32,
    win_h: u32,
    top_width: f32,
    integer: bool,
    x: f32,
    y: f32,
) -> bool {
    let (Some(top), _) = zakuro_gpu::layout(win_w, win_h, ScreenLayout::FiendsCauldron, top_width, integer) else {
        return false;
    };
    let u = (x - top.x) / top.width;
    let v = (y - top.y) / top.height;
    (0.0..(320.0 / 720.0)).contains(&v) && ((165.0 / 1280.0)..=(1125.0 / 1280.0)).contains(&u)
}

/// Tracks whether the classic bottom screen is shown and handles the user's
/// manual toggle (`R-Stick` click on Switch, `F2` / `R-Stick` on PC).
#[derive(Debug, Clone)]
pub struct BottomToggle {
    pub shown: bool,
    /// True once the game has entered battle at least once (cleared upon returning to frontend menus).
    pub played: bool,
    /// While on a merged 16:9 hub or Pause, toggles between the merged hub and `LargeTop`.
    pub menu_override: bool,
    /// While watching a standalone How to Play video, toggles `LargeTop` without altering `shown`.
    pub tutorial_override: bool,
}

impl Default for BottomToggle {
    fn default() -> Self {
        Self::new()
    }
}

impl BottomToggle {
    pub fn new() -> Self {
        Self {
            shown: true,
            played: false,
            menu_override: false,
            tutorial_override: false,
        }
    }

    pub fn update(
        &mut self,
        toggle_pressed: bool,
        said: u32,
        on_special: bool,
        on_pause: bool,
        on_tutorial: bool,
        in_frontend_menu: bool,
    ) -> bool {
        if !on_special && !on_pause {
            self.menu_override = false;
        }
        if !on_tutorial {
            self.tutorial_override = false;
        }
        if said != 0 && !self.played {
            self.played = true;
            self.shown = false;
        } else if (in_frontend_menu || on_special) && self.played {
            self.played = false;
            self.shown = true;
        }
        if toggle_pressed {
            if on_special || on_pause {
                self.menu_override = !self.menu_override;
            } else if on_tutorial {
                self.tutorial_override = !self.tutorial_override;
            } else {
                self.shown = !self.shown;
            }
        }
        if on_tutorial {
            self.tutorial_override
        } else {
            self.shown
        }
    }
}

/// Snapshot computed before `run_frame()` to feed into `post_frame()`.
#[derive(Debug, Clone, Copy)]
pub struct PreFrame {
    pub on_title: bool,
    pub on_pause: bool,
    pub how_to_play: Option<HowToPlayMode>,
    pub in_battle: bool,
    pub res_battle: bool,
    pub bottom_shown: bool,
    pub toggle_bottom_pressed: bool,
    pub in_play: bool,
    pub reset_interpolation: bool,
    /// In-band Together state snapshot for `System::set_together_state(...)` before `run_frame()`.
    pub together_menu: bool,
    pub together_hud: bool,
    pub together_sub: u8,
    pub together_dialog: bool,
}

impl PreFrame {
    /// Whether the caller should drain `gpu_thread` (`gpu.wait_idle()`) before `post_frame()`
    /// so Frame N's exact rasterized Together state (`sub`, `modal`, `drawer`, competing hubs)
    /// is visible before configuring `present_hub.frag`. Returns `false` during steady-state
    /// 3D multiplayer gameplay (`Practice` / `Match HUD`) to preserve full async pipelining.
    pub fn needs_together_gpu_sync(
        &self,
        prev_layout: ScreenLayout,
        prev_sub: u8,
        memory: &mut Memory,
    ) -> bool {
        let steady_play_sub = |s: u8| matches!(s, TOGETHER_SUB_PRACTICE | TOGETHER_SUB_MATCH_HUD);
        let post_together = read_guest_together_state(memory);
        let pre_active = self.together_menu || self.together_hud;
        let post_active = post_together.is_some();
        let was_together = prev_layout == ScreenLayout::Together;
        if !pre_active && !post_active && !was_together {
            return false;
        }
        if was_together
            && pre_active
            && post_active
            && steady_play_sub(prev_sub)
            && steady_play_sub(self.together_sub)
            && post_together == Some(self.together_sub)
        {
            return false;
        }
        true
    }

    /// Whether the caller should drain `gpu_thread` (`gpu.wait_idle()`) before `post_frame()`
    /// so Frame N's exact rasterized menu/hub flags are visible before configuring the 16:9
    /// presenter. Runs on frontend menus (where frames rasterize in <1 ms) and Together menu
    /// transitions, while returning `false` during live Solo/Multiplayer 3D gameplay so async
    /// GPU pipelining runs at full speed.
    pub fn needs_frontend_gpu_sync(
        &self,
        prev_layout: ScreenLayout,
        prev_sub: u8,
        memory: &mut Memory,
    ) -> bool {
        if self.needs_together_gpu_sync(prev_layout, prev_sub, memory) {
            return true;
        }
        !self.in_battle && !self.in_play && !self.res_battle && !self.on_pause
    }
}

/// Presenter and layout updates emitted after `run_frame()`.
#[derive(Debug, Clone, Copy)]
pub struct PostFrame {
    pub layout: ScreenLayout,
    pub layout_changed: bool,
    pub reset_interpolation: bool,
    pub on_pause: bool,
    pub pause_state: Option<u8>,
    pub profile_state: Option<u8>,
    pub unified_state: Option<u8>,
    pub file_modal: bool,
    pub how_to_play: Option<HowToPlayMode>,
    pub chapter_title_right: Option<f32>,
    pub chapter_palutena: bool,
    pub weapon_state: Option<u8>,
    pub cauldron_state: Option<(f32, f32, u32)>,
    pub together_state: Option<(u8, u8)>,
}

/// Full KIU 16:9 merged-screen UI state machine shared between Switch and PC.
#[derive(Debug, Clone)]
pub struct KiuUiState {
    pub bottom: BottomToggle,
    pub layout: ScreenLayout,
    pub out_of_play: u32,
    pub title_quiet: u32,
    pub on_title: bool,
    pub file_modal: bool,
    pub profile_sub: u8,
    pub how_to_play: Option<HowToPlayMode>,
    /// Remaining frames of pulsed `START` injection requested to skip the How-to-Play video.
    pub how_to_play_skip_frames: u16,
    pub weapon_sub: u8,
    pub pause_sub: u8,
    /// Whether the user hid the composited pause bottom screen (`H` key) during the current pause.
    pub pause_hidden: bool,
    /// User-preferred view mode for `ScreenLayout::UnifiedMenu` (`false` = Split Stage, `true` = Focus Overlay).
    pub unified_overlay: bool,
    /// Whether the user pressed `H` in `ScreenLayout::UnifiedMenu` to peek unobstructed full-bleed Top Screen.
    pub unified_hidden: bool,
    /// Active Together / Multiplayer screen sub-state (`0..=10`).
    pub together_sub: u8,
    /// True while KIU's live guest state is the Together Practice Range waiting room (`sub 7`),
    /// including while KIU's in-game Pause (`START` / `P`) overlay is open over Practice Range.
    pub in_together_practice: bool,
    /// True while a native KIU Yes/No/OK dialog modal is open over a Together menu screen.
    pub together_modal: bool,
    /// True while KIU's live `Dialog::UpdateInput` was active on the previous frame (passed
    /// in-band to `draw_together_bot` so transition fade quads are never mistaken for dimmers).
    pub together_dialog_active: bool,
    /// True while Lobby's Set `WEAPONS`/`POWERS` drawer is open (`sub == 3 | 4`).
    pub together_drawer: bool,
    /// Short black-screen transition holdover frames preventing `LargeTop` flash while leaving
    /// `ScreenLayout::Together` into `ModeSelect` / `WeaponSelect` / `Mystery Bonus`.
    pub together_hold: u8,
    /// Consecutive frames that an automatic `ScreenLayout::LargeTop` fallback has been requested
    /// while transitioning out of a single-screen layout (`TopOnly` or a merged 16:9 hub).
    /// Prevents 1-6 frame dual-screen flashes during menu fade/load handoffs while letting genuine
    /// un-merged dual-screen menus (`Vault`, `Options`, `Treasure Hunt`, etc.) open cleanly.
    pub large_top_debounce: u8,
    /// Whether the user hid compact team HP strips during Live Multiplayer Combat (`Tab`/`H`).
    pub together_hide_teams: bool,
    pub cauldron_cursor_x: f32,
    pub cauldron_opacity: f32,
    pub cauldron_hold: u8,
    /// Snapshot of the save file's UTF-16LE profile name loaded into `OnlineManager+0xCC`
    /// when Together Mode initialized, so clearing the Multiplayer nickname restores it
    /// without touching `00.SAV` on disk.
    mp_orig_save_name: Option<[u8; 22]>,
}

impl Default for KiuUiState {
    fn default() -> Self {
        Self::new()
    }
}

impl KiuUiState {
    pub fn new() -> Self {
        Self {
            bottom: BottomToggle::new(),
            layout: ScreenLayout::LargeTop,
            out_of_play: u32::MAX,
            title_quiet: u32::MAX,
            on_title: false,
            file_modal: false,
            profile_sub: 1,
            how_to_play: None,
            how_to_play_skip_frames: 0,
            weapon_sub: 0,
            pause_sub: 0,
            pause_hidden: false,
            unified_overlay: false,
            unified_hidden: false,
            together_sub: 0,
            in_together_practice: false,
            together_modal: false,
            together_dialog_active: false,
            together_drawer: false,
            together_hold: 0,
            large_top_debounce: 0,
            together_hide_teams: false,
            cauldron_cursor_x: 0.0,
            cauldron_opacity: 0.48,
            cauldron_hold: 0,
            mp_orig_save_name: None,
        }
    }

    /// Requests skipping the currently playing How-to-Play tutorial movie (including
    /// the mandatory first-time intro before Chapter 1). Returns `true` if How-to-Play
    /// is active and the skip request was armed.
    pub fn request_how_to_play_skip(&mut self) -> bool {
        if self.how_to_play.is_some() {
            self.how_to_play_skip_frames = 240;
            true
        } else {
            false
        }
    }

    /// Advances the How-to-Play skip pulse generator by one frame and returns `true`
    /// on frames where `PadState::START` should be injected into KIU so the tutorial
    /// skips cleanly into Chapter 1 (or back to the menu) without softlocking.
    pub fn poll_how_to_play_skip_start(&mut self) -> bool {
        if self.how_to_play.is_none() {
            self.how_to_play_skip_frames = 0;
            return false;
        }
        if self.how_to_play_skip_frames == 0 {
            return false;
        }
        let rem = self.how_to_play_skip_frames;
        self.how_to_play_skip_frames = rem - 1;
        // Hold START for 6 VBlanks out of every 12 (~200ms cadence) to guarantee clean
        // rising-edge detection across KIU's 30 Hz input poll even if pressed during fade-in.
        (rem % 12) >= 6
    }

    /// Toggles visibility of the composited pause bottom screen while paused,
    /// toggles compact team HP strips during Live Multiplayer Combat, or toggles
    /// unobstructed 16:9 Top Screen peek on `ScreenLayout::UnifiedMenu`.
    pub fn toggle_pause_bottom(&mut self) -> bool {
        if self.layout == ScreenLayout::Pause {
            self.pause_hidden = !self.pause_hidden;
            true
        } else if self.layout == ScreenLayout::UnifiedMenu {
            self.unified_hidden = !self.unified_hidden;
            true
        } else if self.layout == ScreenLayout::Together && self.together_sub == TOGETHER_SUB_MATCH_HUD {
            self.together_hide_teams = !self.together_hide_teams;
            true
        } else {
            false
        }
    }

    /// Toggles `ScreenLayout::UnifiedMenu` between Split Stage (zero-obstruction
    /// Top + Bottom side-by-side) and Focus Overlay (centered gilded modal card).
    /// Also un-hides the panel if Peek Top (`H`) was active.
    pub fn toggle_unified_mode(&mut self) -> bool {
        if self.layout == ScreenLayout::UnifiedMenu {
            if self.unified_hidden {
                self.unified_hidden = false;
            } else {
                self.unified_overlay = !self.unified_overlay;
            }
            true
        } else {
            false
        }
    }

    /// Presenter sub-state for `ScreenLayout::UnifiedMenu`.
    pub fn effective_unified_sub(&self) -> u8 {
        if self.unified_hidden {
            UNIFIED_SUB_PEEK_TOP
        } else if self.unified_overlay {
            UNIFIED_SUB_OVERLAY
        } else {
            UNIFIED_SUB_SPLIT
        }
    }

    /// Presenter sub-state for `ScreenLayout::Pause`, accounting for the user hide toggle (`H`).
    pub fn effective_pause_sub(&self) -> u8 {
        if self.pause_hidden {
            PAUSE_SUB_HIDDEN
        } else {
            self.pause_sub
        }
    }

    /// Whether the active layout represents live 3D gameplay (Solo `TopOnly`,
    /// or Together Practice Range / Live Multiplayer Combat HUD).
    pub fn is_active_play_layout(&self) -> bool {
        self.layout == ScreenLayout::TopOnly
            || (self.layout == ScreenLayout::Together
                && matches!(self.together_sub, TOGETHER_SUB_PRACTICE | TOGETHER_SUB_MATCH_HUD))
    }

    /// Presenter `(sub, flags)` tuple for `ScreenLayout::Together`.
    pub fn effective_together_state(&self) -> (u8, u8) {
        let mut flags = 0u8;
        if self.together_sub == TOGETHER_SUB_MATCH_HUD && self.together_hide_teams {
            flags |= 1;
        }
        if self.together_modal {
            flags |= 2;
        }
        if self.together_drawer {
            flags |= 4;
        }
        (self.together_sub, flags)
    }

    /// Resets battle-quiet tracking after loading a savestate.
    pub fn on_state_loaded(&mut self) {
        self.out_of_play = u32::MAX;
        self.together_hold = 0;
        self.together_modal = false;
        self.together_dialog_active = false;
        self.together_drawer = false;
        self.mp_orig_save_name = None;
    }

    /// Syncs the user's Multiplayer nickname into KIU's `OnlineProfile` name
    /// buffer (`[[0x00D6_35C0] + 0x168] + 0xCC`, 22 bytes UTF-16LE) while Together
    /// Mode is initialized, so lobbies, matches, overhead nameplates, and standings
    /// display and broadcast the Multiplayer nickname without altering the save file (`00.SAV`).
    ///
    /// Note: `[online_mgr + 0xCC]` is KIU's embedded `GocoManager` object (not the
    /// player name!); the name lives inside the heap-allocated `OnlineProfile*` at
    /// `[online_mgr + 0x168]`.
    ///
    /// If `nickname` is blank, restores the original save-file profile name that
    /// `OnlineProfile::InitLocalProfile` loaded when entering Together Mode.
    pub fn sync_multiplayer_nickname(&mut self, memory: &mut Memory, nickname: &str) {
        let online_mgr = memory.peek32(kiu_bss(KIU_ONLINE_MGR_GLOBAL));
        if !(0x00D0_0000..0x2000_0000).contains(&online_mgr) || (online_mgr & 3) != 0 {
            self.mp_orig_save_name = None;
            return;
        }
        if (memory.peek32(online_mgr + KIU_ONLINE_MGR_INIT_OFFSET) & 0xFF) == 0 {
            self.mp_orig_save_name = None;
            return;
        }
        let online_profile = memory.peek32(online_mgr + KIU_ONLINE_MGR_PROFILE_OFFSET);
        if !(0x0800_0000..0x2000_0000).contains(&online_profile) || (online_profile & 3) != 0 {
            self.mp_orig_save_name = None;
            return;
        }
        let name_addr = online_profile + KIU_ONLINE_PROFILE_NAME_OFFSET;
        let mut raw = [0u8; 24];
        for i in 0..6u32 {
            let word = memory.peek32(name_addr + i * 4).to_le_bytes();
            raw[(i as usize) * 4..(i as usize) * 4 + 4].copy_from_slice(&word);
        }
        let mut current = [0u8; 22];
        current.copy_from_slice(&raw[..22]);

        if self.mp_orig_save_name.is_none() {
            // Wait until `OnlineProfile::InitLocalProfile` (`0x64584c`) populates a
            // non-empty NUL-terminated UTF-16LE name (`+0xCC != 0` and `+0xE0 == 0`).
            if (current[0] == 0 && current[1] == 0) || current[20] != 0 || current[21] != 0 {
                return;
            }
            self.mp_orig_save_name = Some(current);
        }

        let desired = encode_mp_name_utf16le(nickname)
            .unwrap_or_else(|| self.mp_orig_save_name.unwrap_or(current));
        if current != desired && memory.is_writable(name_addr, desired.len() as u32) {
            memory.write_bytes(name_addr, &desired);
        }
    }

    /// Updates pre-frame GPU flags, pause detection, and battle/menu state.
    pub fn pre_frame(
        &mut self,
        gpu_flags: &Flags,
        memory: &mut Memory,
        said: u32,
        toggle_bottom_pressed: bool,
    ) -> PreFrame {
        let on_title = gpu_flags.on_title.swap(false, Ordering::Relaxed);
        let guest_pause = read_guest_pause_state(memory);
        let on_pause = guest_pause.is_some();
        let guest_together = read_guest_together_state(memory);
        let on_together_play = matches!(guest_together, Some(TOGETHER_SUB_PRACTICE | TOGETHER_SUB_MATCH_HUD));
        let on_together_hud = matches!(
            guest_together,
            Some(TOGETHER_SUB_PRACTICE | TOGETHER_SUB_PODIUM | TOGETHER_SUB_MATCH_HUD)
        ) && !on_pause;
        let on_together_menu_pre = guest_together.is_some() && !on_together_play && !on_pause;
        let how_to_play = read_guest_how_to_play(memory);
        self.how_to_play = how_to_play;
        if how_to_play.is_none() {
            self.how_to_play_skip_frames = 0;
        }
        let mut reset_interpolation = false;
        if let Some(sub) = guest_pause {
            if pause_sub_mode(sub) != pause_sub_mode(self.pause_sub) {
                reset_interpolation = true;
            }
            self.pause_sub = sub;
        }

        let guest_flow = read_guest_flow_kind(memory);
        let guest_stage_battle = matches!(guest_flow, Some(GuestFlowKind::Stage))
            && guest_together.is_none()
            && how_to_play.is_none();
        // While transitioning between segments of an active chapter (e.g. Air -> Midstage Progress -> Land/Boss/Air 2),
        // `active_flow` is temporarily `0` (`Transition`) while `self.bottom.played` is still `true` (until KIU
        // actually enters a `MenuFlow` such as Continue / Results / SoloHub). Hold `in_battle` across that load
        // so the 3DS battery icon never flips `BottomToggle` into 2-screen `LargeTop` mid-chapter!
        let guest_midstage_load = matches!(guest_flow, Some(GuestFlowKind::Transition))
            && self.bottom.played
            && guest_together.is_none()
            && how_to_play.is_none();
        let guest_menu_flow = matches!(guest_flow, Some(GuestFlowKind::Menu));

        let big_portrait = gpu_flags.big_portrait.swap(false, Ordering::Relaxed);
        self.out_of_play = if said != 0
            || big_portrait
            || on_together_play
            || guest_stage_battle
            || guest_midstage_load
        {
            0
        } else if guest_menu_flow {
            u32::MAX
        } else {
            self.out_of_play.saturating_add(1)
        };
        let in_battle = self.out_of_play <= 90;
        let in_frontend_menu = gpu_flags.on_frontend_menu.swap(false, Ordering::Relaxed) && !in_battle;
        let on_file_pre = gpu_flags.on_file_select.load(Ordering::Relaxed) && !in_battle;
        let on_profile_pre = gpu_flags.on_profile.load(Ordering::Acquire) && !in_battle;
        self.title_quiet = if on_file_pre || on_profile_pre {
            u32::MAX
        } else if on_title && !in_battle {
            0
        } else {
            self.title_quiet.saturating_add(1)
        };
        let on_title_pre = self.title_quiet <= 15 && !in_battle && !on_file_pre && !on_profile_pre;
        let on_special_pre = (on_title_pre
            || gpu_flags.on_fuse.load(Ordering::Relaxed)
            || gpu_flags.on_cauldron.load(Ordering::Relaxed)
            || gpu_flags.on_chapter.load(Ordering::Relaxed)
            || gpu_flags.on_mode.load(Ordering::Relaxed)
            || gpu_flags.on_solo.load(Ordering::Relaxed)
            || gpu_flags.on_weapon.load(Ordering::Relaxed)
            || on_together_menu_pre
            || on_file_pre
            || on_profile_pre)
            && !in_battle;

        let effective_said = if said != 0 {
            said
        } else if guest_stage_battle {
            1
        } else {
            0
        };
        let res_battle = effective_said != 0
            || on_together_play
            || (self.bottom.played && !in_frontend_menu && !on_special_pre);
        let on_tutorial_movie = how_to_play.is_some() || (in_battle && !res_battle);
        let on_unmerged_menu_pre = !in_battle
            && !on_title_pre
            && !on_special_pre
            && !on_pause
            && !on_tutorial_movie
            && (self.layout == ScreenLayout::UnifiedMenu || self.bottom.menu_override);
        let bottom_shown = self.bottom.update(
            toggle_bottom_pressed,
            effective_said,
            on_special_pre || on_together_hud || on_unmerged_menu_pre,
            on_pause,
            on_tutorial_movie,
            in_frontend_menu || on_together_menu_pre,
        );
        gpu_flags.menu_override.store(self.bottom.menu_override, Ordering::Relaxed);
        let in_play = (!bottom_shown || on_together_play) && !on_special_pre && !on_pause && guest_together != Some(TOGETHER_SUB_PODIUM);
        gpu_flags.in_play.store(in_play, Ordering::Relaxed);
        gpu_flags.in_battle.store(in_battle, Ordering::Relaxed);
        gpu_flags.active_battle.store(res_battle, Ordering::Relaxed);
        gpu_flags.on_pause.store(on_pause, Ordering::Relaxed);
        gpu_flags.on_together_hud.store(on_together_hud, Ordering::Relaxed);
        let together_menu = guest_together.is_some() && !on_pause;
        let together_sub = guest_together.unwrap_or(self.together_sub);
        let together_dialog = self.together_dialog_active;
        // Fallback atomics for non-inband callers (ignored by `Gpu::take_flags` once
        // `System::set_together_state` drives Together state in-band via `Gx::SetTogetherState`).
        gpu_flags.on_together_menu.store(together_menu, Ordering::Relaxed);
        if let Some(sub) = guest_together {
            gpu_flags.together_sub.store(sub, Ordering::Relaxed);
        }
        gpu_flags.together_modal.store(together_dialog, Ordering::Relaxed);

        PreFrame {
            on_title,
            on_pause,
            how_to_play,
            in_battle,
            res_battle,
            bottom_shown,
            toggle_bottom_pressed,
            in_play,
            reset_interpolation,
            together_menu,
            together_hud: on_together_hud,
            together_sub,
            together_dialog,
        }
    }

    /// Resolves post-frame layout selection and Vulkan hub shader uniforms.
    ///
    /// When `supports_merged_hubs` is `false` (e.g. OpenGL fallback), merged
    /// 16:9 hub screens fall back cleanly to `ScreenLayout::LargeTop`.
    pub fn post_frame(
        &mut self,
        gpu_flags: &Flags,
        memory: &mut Memory,
        pre: PreFrame,
        touching_cauldron_slider: bool,
        supports_merged_hubs: bool,
    ) -> PostFrame {
        let in_battle = pre.in_battle;
        if gpu_flags.on_title.load(Ordering::Relaxed) && !in_battle {
            self.title_quiet = 0;
        }
        let on_file_post = gpu_flags.on_file_select.load(Ordering::Relaxed) && !in_battle;
        let on_profile_raw = gpu_flags.on_profile.load(Ordering::Acquire) && !in_battle;
        if on_file_post || on_profile_raw {
            self.title_quiet = u32::MAX;
        }
        let on_title_active = self.title_quiet <= 15 && !in_battle && !on_file_post && !on_profile_raw;
        self.on_title = on_title_active;

        let on_fuse_post = gpu_flags.on_fuse.load(Ordering::Relaxed) && !in_battle && !on_title_active;
        let on_cauldron_post = gpu_flags.on_cauldron.load(Ordering::Relaxed)
            && !in_battle
            && !on_title_active
            && !on_fuse_post;
        let on_chapter_post = gpu_flags.on_chapter.load(Ordering::Acquire)
            && !in_battle
            && !on_title_active
            && !on_fuse_post
            && !on_cauldron_post;
        let on_solo_post = gpu_flags.on_solo.load(Ordering::Relaxed)
            && !in_battle
            && !on_title_active
            && !on_fuse_post
            && !on_cauldron_post
            && !on_chapter_post;
        let on_mode_post = gpu_flags.on_mode.load(Ordering::Relaxed)
            && !in_battle
            && !on_title_active
            && !on_fuse_post
            && !on_cauldron_post
            && !on_chapter_post
            && !on_solo_post;
        let on_weapon_post = gpu_flags.on_weapon.load(Ordering::Relaxed)
            && !in_battle
            && !on_title_active
            && !on_fuse_post
            && !on_cauldron_post
            && !on_chapter_post
            && !on_solo_post
            && !on_mode_post;
        let on_profile_post = on_profile_raw
            && !on_title_active
            && !on_fuse_post
            && !on_cauldron_post
            && !on_chapter_post
            && !on_solo_post
            && !on_mode_post
            && !on_weapon_post;
        let on_file_post = on_file_post
            && !on_fuse_post
            && !on_cauldron_post
            && !on_chapter_post
            && !on_solo_post
            && !on_mode_post
            && !on_weapon_post
            && !on_profile_post;

        let guest_pause_post = read_guest_pause_state(memory);
        let on_pause_post = pre.on_pause && guest_pause_post.is_some();
        let guest_together_post = read_guest_together_state(memory);
        let how_to_play_post = read_guest_how_to_play(memory);
        self.how_to_play = how_to_play_post;
        if how_to_play_post.is_none() {
            self.how_to_play_skip_frames = 0;
        }
        let bottom_blank = gpu_flags.bottom_blank.load(Ordering::Relaxed);

        let gpu_rendered_valid = gpu_flags.together_rendered_valid.load(Ordering::Acquire);
        let gpu_rendered_active =
            gpu_rendered_valid && gpu_flags.together_rendered_active.load(Ordering::Relaxed);
        let gpu_rendered_sub = gpu_flags.together_rendered_sub.load(Ordering::Relaxed);

        let merged = |layout: ScreenLayout| {
            if self.bottom.menu_override || !supports_merged_hubs {
                ScreenLayout::LargeTop
            } else {
                layout
            }
        };

        let other_merged_post = on_pause_post
            || on_fuse_post
            || on_cauldron_post
            || on_chapter_post
            || on_solo_post
            || on_mode_post
            || on_weapon_post
            || on_profile_post
            || on_file_post;
        let together_live =
            (guest_together_post.is_some() || gpu_rendered_active) && !on_title_active && !other_merged_post;
        let together_holding = if together_live {
            self.together_hold = 24;
            false
        } else if other_merged_post || on_title_active || in_battle || self.bottom.menu_override {
            self.together_hold = 0;
            false
        } else if self.together_hold > 0 {
            self.together_hold -= 1;
            true
        } else {
            false
        };

        self.in_together_practice = guest_together_post == Some(TOGETHER_SUB_PRACTICE);

        let raw_desired_layout = if on_pause_post {
            merged(ScreenLayout::Pause)
        } else if on_fuse_post {
            merged(ScreenLayout::FuseSplitDeck)
        } else if on_cauldron_post {
            merged(ScreenLayout::FiendsCauldron)
        } else if on_chapter_post {
            merged(ScreenLayout::ChapterSelect)
        } else if on_solo_post {
            merged(ScreenLayout::SoloHub)
        } else if on_mode_post {
            merged(ScreenLayout::ModeSelect)
        } else if on_weapon_post {
            merged(ScreenLayout::WeaponSelect)
        } else if on_profile_post {
            merged(ScreenLayout::NewFileProfile)
        } else if on_file_post {
            merged(ScreenLayout::FileSelect)
        } else if together_live || together_holding {
            merged(ScreenLayout::Together)
        } else if on_title_active {
            if self.bottom.menu_override {
                ScreenLayout::LargeTop
            } else {
                ScreenLayout::TopOnly
            }
        } else if !pre.bottom_shown || bottom_blank {
            ScreenLayout::TopOnly
        } else if !in_battle
            && supports_merged_hubs
            && !self.bottom.menu_override
            && !self.bottom.tutorial_override
        {
            ScreenLayout::UnifiedMenu
        } else {
            ScreenLayout::LargeTop
        };

        // Debounce automatic fallbacks from single-screen layouts into `UnifiedMenu` / `LargeTop`
        // so brief hub-handoff / fade-out / `solo_pending_active` gaps stay in clean 16:9
        // `TopOnly` instead of flashing fallback screens. While KIU's SceneManager
        // is mid-load (`GuestFlowKind::Transition`, `active_flow == 0` — e.g. launching a
        // chapter from Fiend's Cauldron), no genuine secondary menu (`Vault`, `Options`,
        // `Continue?`) is loaded yet, so hold `TopOnly` across the entire load instead of
        // letting the 8-frame debounce expire mid-transition!
        const LARGE_TOP_DEBOUNCE_FRAMES: u8 = 8;
        let guest_flow_post = read_guest_flow_kind(memory);
        let is_fallback_layout = matches!(
            raw_desired_layout,
            ScreenLayout::LargeTop | ScreenLayout::UnifiedMenu
        );
        let desired_layout = if is_fallback_layout {
            let bypass = matches!(self.layout, ScreenLayout::LargeTop | ScreenLayout::UnifiedMenu)
                || !supports_merged_hubs
                || self.bottom.menu_override
                || self.bottom.tutorial_override
                || pre.toggle_bottom_pressed
                || in_battle;
            if bypass {
                self.large_top_debounce = LARGE_TOP_DEBOUNCE_FRAMES;
                raw_desired_layout
            } else if matches!(guest_flow_post, Some(GuestFlowKind::Transition)) {
                self.large_top_debounce = 0;
                ScreenLayout::TopOnly
            } else {
                self.large_top_debounce = self.large_top_debounce.saturating_add(1);
                if self.large_top_debounce >= LARGE_TOP_DEBOUNCE_FRAMES {
                    raw_desired_layout
                } else {
                    ScreenLayout::TopOnly
                }
            }
        } else {
            self.large_top_debounce = 0;
            raw_desired_layout
        };

        let mut reset_interpolation = pre.reset_interpolation;
        let mut pause_state = None;
        if let Some(sub) = guest_pause_post.filter(|_| on_pause_post) {
            if pause_sub_mode(sub) != pause_sub_mode(self.pause_sub) {
                reset_interpolation = true;
            }
            self.pause_sub = sub;
            pause_state = Some(self.effective_pause_sub());
        } else if !on_pause_post {
            self.pause_hidden = false;
        }

        let mut profile_state = None;
        if on_profile_post {
            let sub = gpu_flags.profile_sub.load(Ordering::Relaxed).max(1);
            if sub != self.profile_sub {
                self.profile_sub = sub;
                reset_interpolation = true;
            }
            profile_state = Some(sub);
        }

        let chapter_palutena = on_chapter_post && gpu_flags.chapter_palutena.load(Ordering::Relaxed);
        let chapter_title_right = if on_chapter_post {
            let raw_bits = gpu_flags.chapter_title_right.load(Ordering::Relaxed);
            Some(if raw_bits != 0 { f32::from_bits(raw_bits) } else { 302.0 })
        } else {
            None
        };

        let mut weapon_state = None;
        if on_weapon_post {
            let sub = gpu_flags.weapon_sub.load(Ordering::Relaxed).max(1);
            if sub != self.weapon_sub {
                self.weapon_sub = sub;
                reset_interpolation = true;
            }
            weapon_state = Some(sub);
        }

        let cauldron_state = if on_cauldron_post {
            let raw_bits = gpu_flags.cauldron_cursor_x.load(Ordering::Relaxed);
            let cx = if raw_bits != 0 { f32::from_bits(raw_bits) } else { 237.4 };
            if self.cauldron_cursor_x > 0.0 && (cx - self.cauldron_cursor_x).abs() > 0.04 {
                self.cauldron_hold = 30;
            } else if touching_cauldron_slider {
                self.cauldron_hold = 30;
            }
            self.cauldron_cursor_x = cx;
            if touching_cauldron_slider || self.cauldron_hold > 0 {
                if !touching_cauldron_slider {
                    self.cauldron_hold = self.cauldron_hold.saturating_sub(1);
                }
                self.cauldron_opacity = (self.cauldron_opacity + 0.16).min(1.0);
            } else {
                self.cauldron_opacity = (self.cauldron_opacity - 0.035).max(0.48);
            }
            let hud_visible = gpu_flags.cauldron_hud.load(Ordering::Relaxed);
            let room_rgb = gpu_flags.cauldron_room_rgb.load(Ordering::Relaxed);
            let hud_flags = (hud_visible as u32) | (room_rgb << 8);
            Some((cx.clamp(16.0, 304.0), self.cauldron_opacity, hud_flags))
        } else {
            self.cauldron_cursor_x = 0.0;
            self.cauldron_opacity = 0.48;
            self.cauldron_hold = 0;
            None
        };

        let dialog_active = aot_overrides::tick_dialog_active();
        self.together_dialog_active = dialog_active;
        // Note: NEVER overwrite `gpu_flags.on_together_menu` / `together_sub` / `together_modal`
        // here — Together state is delivered in-band via `Gx::SetTogetherState` before each frame
        // so `gpu_thread` never races with `post_frame()`.
        let together_state = if desired_layout == ScreenLayout::Together {
            if together_holding && !gpu_rendered_active {
                // Pure-black transition holdover frame: present through native passthrough
                // (`sub 0`, flags `0`) so non-native subs (`1 | 5`) never paint borders over black.
                self.together_modal = false;
                self.together_drawer = false;
                Some((TOGETHER_SUB_ROOT, 0))
            } else {
                let sub = if gpu_rendered_active {
                    gpu_rendered_sub
                } else {
                    guest_together_post.unwrap_or(self.together_sub)
                };
                if sub != self.together_sub {
                    self.together_sub = sub;
                    reset_interpolation = true;
                }
                let is_native_sub = matches!(
                    sub,
                    TOGETHER_SUB_ROOT
                        | TOGETHER_SUB_MODE_SELECT
                        | TOGETHER_SUB_LOBBY
                        | TOGETHER_SUB_GEAR_SETS
                        | TOGETHER_SUB_RULES
                        | TOGETHER_SUB_STANDINGS
                );
                let supports_modal = sub <= TOGETHER_SUB_RULES || sub == TOGETHER_SUB_STANDINGS;
                let gpu_modal = gpu_flags.on_together_modal_gpu.load(Ordering::Relaxed);
                self.together_modal = if !gpu_rendered_valid {
                    supports_modal && (dialog_active || gpu_modal)
                } else if !gpu_rendered_active {
                    false
                } else if is_native_sub {
                    gpu_modal
                } else {
                    supports_modal && (dialog_active || gpu_modal)
                };
                self.together_drawer = matches!(sub, TOGETHER_SUB_LOBBY | TOGETHER_SUB_GEAR_SETS)
                    && !self.together_modal
                    && (!gpu_rendered_valid || gpu_rendered_active)
                    && gpu_flags.on_together_drawer_gpu.load(Ordering::Relaxed);
                Some(self.effective_together_state())
            }
        } else {
            self.together_modal = false;
            self.together_drawer = false;
            None
        };

        let layout_changed = desired_layout != self.layout;
        if layout_changed {
            let stays_in_battle_top = matches!(
                (self.layout, desired_layout),
                (ScreenLayout::TopOnly, ScreenLayout::LargeTop)
                    | (ScreenLayout::LargeTop, ScreenLayout::TopOnly)
            );
            self.layout = desired_layout;
            if !stays_in_battle_top {
                reset_interpolation = true;
            }
        }
        self.file_modal = on_file_post
            && desired_layout == ScreenLayout::FileSelect
            && gpu_flags.on_file_modal.load(Ordering::Relaxed);

        if desired_layout != ScreenLayout::UnifiedMenu {
            self.unified_hidden = false;
        }
        let unified_state = (desired_layout == ScreenLayout::UnifiedMenu)
            .then(|| self.effective_unified_sub());

        PostFrame {
            layout: desired_layout,
            layout_changed,
            reset_interpolation,
            on_pause: on_pause_post,
            pause_state,
            profile_state,
            unified_state,
            file_modal: self.file_modal,
            how_to_play: how_to_play_post,
            chapter_title_right,
            chapter_palutena,
            weapon_state,
            cauldron_state,
            together_state,
        }
    }

    /// Convenience wrapper mapping host window coordinates using the active layout and sub-modes.
    pub fn touch(
        &self,
        win_w: u32,
        win_h: u32,
        top_width: f32,
        integer: bool,
        x: f32,
        y: f32,
    ) -> Option<(u16, u16)> {
        if self.layout == ScreenLayout::Together {
            return touch_on_bottom_together(
                win_w,
                win_h,
                top_width,
                integer,
                self.together_sub,
                self.together_modal,
                self.together_drawer,
                x,
                y,
            );
        }
        if self.layout == ScreenLayout::NewFileProfile {
            return touch_on_profile(win_w, win_h, top_width, integer, self.profile_sub, x, y);
        }
        if self.layout == ScreenLayout::UnifiedMenu {
            return touch_on_unified(
                win_w,
                win_h,
                top_width,
                integer,
                self.effective_unified_sub(),
                x,
                y,
            );
        }
        if self.layout == ScreenLayout::FileSelect && self.file_modal {
            let (_, bottom_vp) = zakuro_gpu::layout(win_w, win_h, self.layout, top_width, integer);
            if let Some(bottom) = bottom_vp {
                let u = (x - bottom.x) / bottom.width;
                let v = (y - bottom.y) / bottom.height;
                if (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v) {
                    let wx = u * 426.66666;
                    let wy = v * 240.0;
                    let sx = 160.0 + (wx - 213.33333) / 0.65;
                    let sy = 120.0 + (wy - 120.0) / 0.65;
                    if (0.0..=319.0).contains(&sx) && (0.0..=239.0).contains(&sy) {
                        return Some((sx as u16, sy as u16));
                    }
                }
            }
            return None;
        }
        touch_on_bottom(
            win_w,
            win_h,
            top_width,
            integer,
            self.layout,
            self.weapon_sub,
            self.effective_pause_sub(),
            x,
            y,
        )
    }

    /// Standard 16:9 top width used by KIU's merged layouts (`426.666...`).
    pub const KIU_TOP_WIDTH: f32 = TOP_WIDTH;
}

/// Embedded C function overrides for Kid Icarus: Uprising (USA, `0004000000030100`).
pub const KIU_USA_C_OVERRIDES: [(&str, &str); 3] = [
    ("kiu_aim_mode.c", include_str!("../overrides-usa/kiu_aim_mode.c")),
    ("kiu_air_aim.c", include_str!("../overrides-usa/kiu_air_aim.c")),
    ("kiu_mouse_look.c", include_str!("../overrides-usa/kiu_mouse_look.c")),
];

/// Materializes the built-in KIU (USA) C overrides into `dir`, ready to pass
/// to `recomp3ds::build::Options::overrides`.
pub fn write_usa_overrides(dir: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for (name, source) in KIU_USA_C_OVERRIDES {
        std::fs::write(dir.join(name), source)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_on_bottom_matches_720p_and_scales_to_1080p_and_1440p() {
        // Test scale invariance across 720p, 1080p, 1440p, and pillarboxed 2560x1080 ultrawide.
        let layouts = [
            (ScreenLayout::SoloHub, 0, 0, 0.50, 0.6875),      // Move Out!
            (ScreenLayout::SoloHub, 0, 0, 0.858, 0.504),      // Arms Altar
            (ScreenLayout::ModeSelect, 0, 0, 0.50, 0.50),
            (ScreenLayout::FileSelect, 0, 0, 0.50, 0.72),
            (ScreenLayout::ChapterSelect, 0, 0, 0.50, 0.50),
            (ScreenLayout::WeaponSelect, 1, 0, 0.25, 0.65),
            (ScreenLayout::WeaponSelect, 2, 0, 0.30, 0.65),
            (ScreenLayout::Pause, 0, 2, 0.50, 0.50),
            (ScreenLayout::Pause, 0, 3, 0.50, 0.50),
            (ScreenLayout::Pause, 0, 9, 0.92, 0.95),
            (ScreenLayout::NewFileProfile, 0, 1, 0.78, 0.30),
            (ScreenLayout::NewFileProfile, 0, 2, 0.78, 0.45),
            (ScreenLayout::FiendsCauldron, 0, 0, 0.05, 0.90),
            (ScreenLayout::TopOnly, 0, 0, 0.50, 0.50),
        ];

        for (layout, wsub, psub, u, v) in layouts {
            let p720 = touch_on_bottom(1280, 720, TOP_WIDTH, false, layout, wsub, psub, u * 1280.0, v * 720.0);
            let p1080 = touch_on_bottom(1920, 1080, TOP_WIDTH, false, layout, wsub, psub, u * 1920.0, v * 1080.0);
            let p1440 = touch_on_bottom(2560, 1440, TOP_WIDTH, false, layout, wsub, psub, u * 2560.0, v * 1440.0);
            assert!(p720.is_some(), "expected hit at 720p for {layout:?} ({wsub}, {psub})");
            let (x7, y7) = p720.unwrap();
            let (x10, y10) = p1080.unwrap();
            let (x14, y14) = p1440.unwrap();
            assert!((x7 as i32 - x10 as i32).abs() <= 1 && (y7 as i32 - y10 as i32).abs() <= 1,
                "1080p mismatch for {layout:?}: 720p={p720:?} vs 1080p={p1080:?}");
            assert!((x7 as i32 - x14 as i32).abs() <= 1 && (y7 as i32 - y14 as i32).abs() <= 1,
                "1440p mismatch for {layout:?}: 720p={p720:?} vs 1440p={p1440:?}");

            // Pillarboxed 2560x1080: 16:9 content is centered at x = 320..2240 (width 1920).
            let ux = 320.0 + u * 1920.0;
            let uy = v * 1080.0;
            let puw = touch_on_bottom(2560, 1080, TOP_WIDTH, false, layout, wsub, psub, ux, uy);
            assert!(puw.is_some(), "expected hit on pillarboxed ultrawide for {layout:?}");
            let (xu, yu) = puw.unwrap();
            assert!((x7 as i32 - xu as i32).abs() <= 1 && (y7 as i32 - yu as i32).abs() <= 1,
                "ultrawide mismatch for {layout:?}: 720p={p720:?} vs uw={puw:?}");
        }
    }

    #[test]
    fn cauldron_back_button_and_slider_scale_across_resolutions() {
        // Bottom-left back button hits (16, 221) at both 720p and 1440p.
        assert_eq!(
            touch_on_bottom(1280, 720, TOP_WIDTH, false, ScreenLayout::FiendsCauldron, 0, 0, 80.0, 650.0),
            Some((16, 221))
        );
        assert_eq!(
            touch_on_bottom(2560, 1440, TOP_WIDTH, false, ScreenLayout::FiendsCauldron, 0, 0, 160.0, 1300.0),
            Some((16, 221))
        );
        // Slider hit test matches 720p and 1440p.
        assert!(is_touching_cauldron_slider(1280, 720, TOP_WIDTH, false, 640.0, 150.0));
        assert!(is_touching_cauldron_slider(2560, 1440, TOP_WIDTH, false, 1280.0, 300.0));
        assert!(!is_touching_cauldron_slider(2560, 1440, TOP_WIDTH, false, 100.0, 1200.0));
    }

    #[test]
    fn kiu_ui_state_switches_between_merged_hubs_and_battle() {
        let mut ui = KiuUiState::new();
        let flags = Flags::default();
        let mut mem = Memory::new(false, 64 * 1024 * 1024);

        // Solo Hub on Vulkan -> ScreenLayout::SoloHub
        flags.on_solo.store(true, Ordering::Relaxed);
        let pre = ui.pre_frame(&flags, &mut mem, 0, false);
        assert!(!pre.in_play);
        let post = ui.post_frame(&flags, &mut mem, pre, false, true);
        assert_eq!(post.layout, ScreenLayout::SoloHub);
        assert!(post.layout_changed);

        // OpenGL fallback -> ScreenLayout::LargeTop
        let pre_gl = ui.pre_frame(&flags, &mut mem, 0, false);
        let post_gl = ui.post_frame(&flags, &mut mem, pre_gl, false, false);
        assert_eq!(post_gl.layout, ScreenLayout::LargeTop);

        // Enter battle -> ScreenLayout::TopOnly and in_play = true
        flags.on_solo.store(false, Ordering::Relaxed);
        let pre_b = ui.pre_frame(&flags, &mut mem, GAME_FLYING, false);
        assert!(pre_b.in_play);
        assert!(pre_b.in_battle);
        let post_b = ui.post_frame(&flags, &mut mem, pre_b, false, true);
        assert_eq!(post_b.layout, ScreenLayout::TopOnly);
    }

    #[test]
    fn effective_top_width_expands_battles_and_caps_21x9_menus_to_16x9() {
        let w4x3 = CLASSIC_4X3_WIDTH;
        let w16x10 = WIDE_16X10_WIDTH;
        let w16x9 = 240.0 * 16.0 / 9.0;
        let w21x9 = 560.0;
        // Battles & TopOnly render natively at 4:3 / 16:10 / 5:3 / 16:9 / 21:9
        assert!((effective_top_width(w4x3, ScreenLayout::TopOnly, false) - w4x3).abs() < 1e-4);
        assert!((effective_top_width(w4x3, ScreenLayout::TopOnly, true) - w4x3).abs() < 1e-4);
        assert!((effective_top_width(w16x10, ScreenLayout::TopOnly, false) - w16x10).abs() < 1e-4);
        assert!((effective_top_width(w16x10, ScreenLayout::TopOnly, true) - w16x10).abs() < 1e-4);
        assert!((effective_top_width(TOP_WIDTH, ScreenLayout::TopOnly, false) - TOP_WIDTH).abs() < 1e-4);
        assert!((effective_top_width(w16x9, ScreenLayout::TopOnly, false) - w16x9).abs() < 1e-4);
        assert!((effective_top_width(w21x9, ScreenLayout::TopOnly, false) - w21x9).abs() < 1e-4);
        // 16:9 fills menus cleanly; 4:3, 16:10, & 21:9 keep merged 16:9 hubs aligned at FUSE_DECK_WIDTH
        for menu in [
            ScreenLayout::SoloHub,
            ScreenLayout::ChapterSelect,
            ScreenLayout::FiendsCauldron,
            ScreenLayout::WeaponSelect,
            ScreenLayout::Pause,
            ScreenLayout::NewFileProfile,
            ScreenLayout::FuseSplitDeck,
        ] {
            assert!((effective_top_width(w4x3, menu, false) - FUSE_DECK_WIDTH).abs() < 1e-4);
            assert!((effective_top_width(w16x10, menu, false) - FUSE_DECK_WIDTH).abs() < 1e-4);
            assert!((effective_top_width(TOP_WIDTH, menu, false) - TOP_WIDTH).abs() < 1e-4);
            assert!((effective_top_width(w16x9, menu, false) - w16x9).abs() < 1e-4);
            assert!((effective_top_width(w21x9, menu, false) - FUSE_DECK_WIDTH).abs() < 1e-4);
        }
        assert!((effective_top_width(w21x9, ScreenLayout::TopOnly, true) - FUSE_DECK_WIDTH).abs() < 1e-4);
    }

    #[test]
    fn file_modal_touch_maps_centered_coordinates_without_bottom_crop() {
        let mut ui = KiuUiState::new();
        ui.layout = ScreenLayout::FileSelect;
        ui.file_modal = true;
        // Center of 1280x720 (`wx = 213.333`, `wy = 120.0`) maps to bottom `(160, 120)`.
        let center = ui.touch(1280, 720, FUSE_DECK_WIDTH, false, 640.0, 120.0 * 3.0);
        assert_eq!(center, Some((160, 120)));
        // Bottom Confirm/Cancel band (`sy = 220` -> `wy = 185.0`) remains inside 240p and hits cleanly!
        let bottom_btn = ui.touch(1280, 720, FUSE_DECK_WIDTH, false, 640.0, 185.0 * 3.0);
        assert_eq!(bottom_btn, Some((160, 220)));
    }

    #[test]
    fn pause_bottom_screen_is_uncropped_and_hideable() {
        let mut ui = KiuUiState::new();
        ui.layout = ScreenLayout::Pause;
        ui.pause_sub = 2;

        // Top-left corner of the 256x192 card (card_x0 = 85.333, card_y0 = 24.0 at 240p -> 3x at 720p)
        // maps cleanly into the top strip (y < 42) so Training Mode's exit arrow is fully clickable!
        let top_left = ui.touch(1280, 720, FUSE_DECK_WIDTH, false, (85.333 + 12.0) * 3.0, (24.0 + 12.0) * 3.0);
        let (bx, by) = top_left.expect("top-left pause strip must be clickable");
        assert!(bx < 25 && by < 25, "expected top-left corner hit, got ({bx}, {by})");

        // Bottom-right corner of the 256x192 card maps cleanly near (319, 239).
        let bot_right = ui.touch(1280, 720, FUSE_DECK_WIDTH, false, (85.333 + 248.0) * 3.0, (24.0 + 186.0) * 3.0);
        let (bx, by) = bot_right.expect("bottom-right pause corner must be clickable");
        assert!(bx > 300 && by > 225, "expected bottom-right corner hit, got ({bx}, {by})");

        // Pressing H hides the pause bottom screen and suppresses touch hits until shown again.
        assert!(ui.toggle_pause_bottom());
        assert_eq!(ui.effective_pause_sub(), PAUSE_SUB_HIDDEN);
        assert_eq!(ui.touch(1280, 720, FUSE_DECK_WIDTH, false, 640.0, 360.0), None);
        assert!(ui.toggle_pause_bottom());
        assert_eq!(ui.effective_pause_sub(), 2);
        assert!(ui.touch(1280, 720, FUSE_DECK_WIDTH, false, 640.0, 360.0).is_some());
    }

    #[test]
    fn together_state_detection_priority_and_touch_scaling() {
        use zakuro_core::memory::{MemoryState, Permission};
        let mut ui = KiuUiState::new();
        let flags = Flags::default();
        let mut mem = Memory::new(false, 64 * 1024 * 1024);
        mem.map(0x00D6_0000, 0x2000_0000, 0x0020_0000, Permission::RW, MemoryState::Private);

        let write_u32 = |m: &mut Memory, addr: u32, v: u32| {
            m.write_bytes(addr, &v.to_le_bytes());
        };
        let set_menu = |m: &mut Memory, tag: &[u8; 8], id: u32| {
            m.write_bytes(0x00E6_CEB4, tag);
            write_u32(m, 0x00E6_CECC, id);
        };

        // Without valid `_m/dl` tag, Together stays inactive.
        assert_eq!(read_guest_together_state(&mut mem), None);

        // Together Root (270_m/dl, id 27)
        set_menu(&mut mem, b"270_m/dl", 27);
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_ROOT));
        let pre = ui.pre_frame(&flags, &mut mem, 0, false);
        assert!(!pre.in_play);
        let post = ui.post_frame(&flags, &mut mem, pre, false, true);
        assert_eq!(post.layout, ScreenLayout::Together);
        assert_eq!(post.together_state, Some((TOGETHER_SUB_ROOT, 0)));

        // Connection List (280_m/dl, id 28)
        set_menu(&mut mem, b"280_m/dl", 28);
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_CONN_LIST));

        // Mode Select (320_m/dl, id 32), Players (330_m/dl, id 33), Rules (310_m/dl, id 31)
        set_menu(&mut mem, b"320_m/dl", 32);
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_MODE_SELECT));
        set_menu(&mut mem, b"330_m/dl", 33);
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_PLAYERS));
        set_menu(&mut mem, b"310_m/dl", 31);
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_RULES));

        // 340_m/dl (id 34) disambiguation: Phase C Mystery Bonus (sub 9) vs Phase D Final Standings (sub 11)
        set_menu(&mut mem, b"340_m/dl", 34);
        write_u32(&mut mem, 0x00EE_3028, 0x0000_0001);
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_BONUS));
        write_u32(&mut mem, 0x00EE_3028, 0xFFFF_FFFF);
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_STANDINGS));

        // Map FCRAM scratch page to test MenuOnlineRsltte::state (`rslt_state < 22` vs `>= 22`)
        // AND Phase A (`GAME!` / `TIME UP`) vs Phase B (Victory Podium) pointer checks!
        mem.map(0x0810_0000, 0x2020_0000, 0x0001_0000, Permission::RW, MemoryState::Private);
        let scene_ptr = 0x0810_0000u32;
        let menu_ptr = 0x0810_1000u32;
        write_u32(&mut mem, 0x00E6_F98C, scene_ptr);
        write_u32(&mut mem, scene_ptr + 0x0C, menu_ptr);
        write_u32(&mut mem, menu_ptr + 0x72C, 34);
        write_u32(&mut mem, menu_ptr + 0x760, 14); // rslt_state < 22 -> Bonus even when 0x00EE_3028 == 0xFFFF_FFFF
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_BONUS));
        write_u32(&mut mem, menu_ptr + 0x760, 22); // rslt_state >= 22 -> Final Standings
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_STANDINGS));
        write_u32(&mut mem, 0x00E6_F98C, 0);

        // 430_m/dl disambiguation: Gear Sets vs Host Lobby vs Practice vs Live Match vs Phase A vs Phase B Podium
        set_menu(&mut mem, b"430_m/dl", 43);
        write_u32(&mut mem, 0x00DB_7B40, 0);
        write_u32(&mut mem, 0x00EE_30A8, 0);
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_GEAR_SETS));

        // WeaponSelect overrides Together Gear Sets when user enters Weapons/Powers
        flags.on_weapon.store(true, Ordering::Relaxed);
        let pre_w = ui.pre_frame(&flags, &mut mem, 0, false);
        let post_w = ui.post_frame(&flags, &mut mem, pre_w, false, true);
        assert_eq!(post_w.layout, ScreenLayout::WeaponSelect);
        flags.on_weapon.store(false, Ordering::Relaxed);

        // Active UDS room -> Host/Joiner Lobby
        write_u32(&mut mem, 0x00DB_7B40, 0x141D_BA74);
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_LOBBY));

        // Solo 3D gameplay (Solo Chapter 1 Air/Land Battle & Solo Practice Range) also has
        // `0x00EE_30A8 == 0x101`, but `OnlineManager::initialized` (`[0x00D6_35C0]+0xB0`) is 0!
        // `read_guest_together_state` MUST return `None` so Solo gameplay never gets Together
        // Practice HUD crops or `#0000FF` chroma-key bottom-screen painting!
        let online_mgr = 0x00E1_76F0u32;
        write_u32(&mut mem, KIU_ONLINE_MGR_GLOBAL, online_mgr);
        write_u32(&mut mem, online_mgr + KIU_ONLINE_MGR_INIT_OFFSET, 0);
        write_u32(&mut mem, 0x00E6_F98C, scene_ptr);
        write_u32(&mut mem, scene_ptr + 0x0C, 0);
        write_u32(&mut mem, 0x00EE_30A8, 0x101);
        write_u32(&mut mem, 0x00EE_3158, 0x1);
        write_u32(&mut mem, 0x00EE_3288, 0);
        assert_eq!(read_guest_together_state(&mut mem), None, "Solo Practice Range must not trigger Together");
        write_u32(&mut mem, 0x00EE_3288, 0x11);
        assert_eq!(read_guest_together_state(&mut mem), None, "Solo Chapter battle must not trigger Together");
        write_u32(&mut mem, 0x00E6_F98C, 0);

        // Together Practice Range (`OnlineManager::initialized == 1`) -> active 3D gameplay (`in_play == true`)
        write_u32(&mut mem, online_mgr + KIU_ONLINE_MGR_INIT_OFFSET, 1);
        write_u32(&mut mem, 0x00EE_30A8, 0x101);
        write_u32(&mut mem, 0x00EE_3158, 0x1);
        write_u32(&mut mem, 0x00EE_3288, 0);
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_PRACTICE));
        let pre_p = ui.pre_frame(&flags, &mut mem, 0, false);
        assert!(pre_p.in_play);
        let post_p = ui.post_frame(&flags, &mut mem, pre_p, false, true);
        assert_eq!(post_p.layout, ScreenLayout::Together);
        assert_eq!(post_p.together_state, Some((TOGETHER_SUB_PRACTICE, 0)));
        assert!(ui.is_active_play_layout());

        // Multi-player Together Practice Range Waiting Room: `0x00EE_3288` is non-zero as soon
        // as another human player is present, so `GameStageMgr::stage_flags` bit 2 (`MatchingStage`)
        // MUST keep us in `TOGETHER_SUB_PRACTICE` (sub 7) instead of flashing `TOGETHER_SUB_MATCH_HUD`!
        let stage_mgr = 0x00EB_7858u32;
        write_u32(&mut mem, KIU_GAME_STAGE_MGR_GLOBAL, stage_mgr);
        write_u32(&mut mem, stage_mgr + KIU_GAME_STAGE_FLAGS_OFFSET, KIU_STAGE_FLAG_MATCHING_WAIT);
        write_u32(&mut mem, 0x00EE_3288, 0x11);
        assert_eq!(
            read_guest_together_state(&mut mem),
            Some(TOGETHER_SUB_PRACTICE),
            "multi-player Waiting Room must stay in TOGETHER_SUB_PRACTICE even when 0x00EE_3288 != 0"
        );
        // Solo TryStage (`bit 1`) must return `None` even if `OnlineManager` was not torn down yet.
        write_u32(&mut mem, stage_mgr + KIU_GAME_STAGE_FLAGS_OFFSET, KIU_STAGE_FLAG_TRY_PRACTICE);
        assert_eq!(read_guest_together_state(&mut mem), None);
        // Live Match (`stage_flags == 0` or `0x08`) -> `TOGETHER_SUB_MATCH_HUD`
        write_u32(&mut mem, stage_mgr + KIU_GAME_STAGE_FLAGS_OFFSET, 0x08);
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_MATCH_HUD));
        write_u32(&mut mem, stage_mgr + KIU_GAME_STAGE_FLAGS_OFFSET, 0);

        // Live Multiplayer Match HUD + H-key team strip toggle
        write_u32(&mut mem, 0x00EE_3288, 0x11);
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_MATCH_HUD));
        let pre_m = ui.pre_frame(&flags, &mut mem, 0, false);
        let post_m = ui.post_frame(&flags, &mut mem, pre_m, false, true);
        assert_eq!(post_m.together_state, Some((TOGETHER_SUB_MATCH_HUD, 0)));
        assert!(ui.toggle_pause_bottom());
        assert_eq!(ui.effective_together_state(), (TOGETHER_SUB_MATCH_HUD, 1));

        // Phase A ("GAME!" / "TIME UP"): InfoManager+0xC0 bit 17 is set, but neither podium object
        // (`0x00EE_3170` bit 0) nor `info_battle+0x31B8` bit 16 is active -> stay in MATCH_HUD!
        let p_obj = 0x0810_2000u32;
        let info_battle = 0x0810_4000u32;
        write_u32(&mut mem, 0x00EE_3158, 0x0002_0001);
        write_u32(&mut mem, 0x00EE_3170, p_obj);
        write_u32(&mut mem, p_obj, 0);
        write_u32(&mut mem, 0x00EE_31D8, info_battle);
        write_u32(&mut mem, info_battle + 0x31B8, 0);
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_MATCH_HUD));

        // Phase B (Victory Podium + Hearts): either `p_obj` bit 0 OR `info_battle+0x31B8` bit 16 -> PODIUM
        write_u32(&mut mem, p_obj, 1);
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_PODIUM));
        write_u32(&mut mem, p_obj, 0);
        write_u32(&mut mem, info_battle + 0x31B8, 0x0001_0000);
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_PODIUM));

        // Touch scale invariance across 720p, 1080p, 1440p for key Together sub-states
        let cases = [
            (TOGETHER_SUB_ROOT, 310.0 / 426.66666, 70.0 / 240.0),         // FAR AWAY
            (TOGETHER_SUB_CONN_LIST, 310.0 / 426.66666, 95.0 / 240.0),    // Room row
            (TOGETHER_SUB_MODE_SELECT, 140.0 / 426.66666, 175.0 / 240.0), // Light vs Dark
            (TOGETHER_SUB_LOBBY, 238.0 / 426.66666, 193.0 / 240.0),       // MOVE OUT!
            (TOGETHER_SUB_GEAR_SETS, 213.3 / 426.66666, 161.0 / 240.0),   // Gear set card
            (TOGETHER_SUB_PLAYERS, 380.0 / 426.66666, 195.0 / 240.0),     // Team switch
            (TOGETHER_SUB_RULES, 360.0 / 426.66666, 180.0 / 240.0),       // OK!
            (TOGETHER_SUB_PRACTICE, 328.0 / 426.66666, 12.0 / 240.0),     // PLAYERS tab
            (TOGETHER_SUB_BONUS, 280.0 / 426.66666, 165.0 / 240.0),       // TAKE / CONVERT choice
            (TOGETHER_SUB_STANDINGS, 318.0 / 426.66666, 100.0 / 240.0),   // Standings row
            (TOGETHER_SUB_STANDINGS, 268.0 / 426.66666, 181.0 / 240.0),   // EXIT button
            (TOGETHER_SUB_STANDINGS, 368.0 / 426.66666, 181.0 / 240.0),   // BATTLE AGAIN button
        ];
        for (sub, u, v) in cases {
            let p720 = touch_on_bottom_together(1280, 720, FUSE_DECK_WIDTH, false, sub, false, false, u * 1280.0, v * 720.0);
            let p1080 = touch_on_bottom_together(1920, 1080, FUSE_DECK_WIDTH, false, sub, false, false, u * 1920.0, v * 1080.0);
            let p1440 = touch_on_bottom_together(2560, 1440, FUSE_DECK_WIDTH, false, sub, false, false, u * 2560.0, v * 1440.0);
            assert!(p720.is_some(), "expected hit for Together sub {sub}");
            let (x7, y7) = p720.unwrap();
            let (x10, y10) = p1080.unwrap();
            let (x14, y14) = p1440.unwrap();
            assert!((x7 as i32 - x10 as i32).abs() <= 1 && (y7 as i32 - y10 as i32).abs() <= 1);
            assert!((x7 as i32 - x14 as i32).abs() <= 1 && (y7 as i32 - y14 as i32).abs() <= 1);
        }

        // Exact 1:1 stacked Lobby closed-scroller touch mapping:
        // - Center Set card `(160, 120.5)` -> `(213.33333, 144.5)`
        // - AUTOEQUIP center `(40, 202)` -> `(141.9, 193.4)`
        // - MOVE OUT! center `(208, 207)` -> `(237.9, 193.6)`
        // - RULES tab `(174, 12)` -> `(322.8, 10.4)`
        // - FFA Handicap `<` / `>` arrows `(63, 51)` / `(179, 51)` -> `(245.1, 37.9)` / `(326.3, 37.9)`
        for (wx, wy, exp_x, exp_y) in [
            (213.33333_f32, 144.5_f32, 160_i32, 121_i32),
            (122.0 + (40.0 - 3.2) * 0.54, 173.5 + (202.0 - 165.1) * 0.54, 40, 202),
            (172.0 + (208.0 - 98.1) * 0.60, 175.0 + (207.0 - 176.0) * 0.60, 208, 207),
            (201.0 + 174.0 * 0.70, 2.0 + 12.0 * 0.70, 174, 12),
            (201.0 + 63.0 * 0.70, 26.0 + (51.0 - 34.0) * 0.70, 63, 51),
            (201.0 + 179.0 * 0.70, 26.0 + (51.0 - 34.0) * 0.70, 179, 51),
        ] {
            let hit = touch_on_bottom_together(
                1280,
                720,
                FUSE_DECK_WIDTH,
                false,
                TOGETHER_SUB_LOBBY,
                false,
                false,
                wx * 3.0,
                wy * 3.0,
            )
            .unwrap();
            assert!((hit.0 as i32 - exp_x).abs() <= 1 && (hit.1 as i32 - exp_y).abs() <= 1);
        }

        // Practice Range (`sub == 7`): unclipped PLAYERS/OPTIONS tabs + full 3-slot Power Bar (Slot 0 at bx < 38)
        let prac_players = touch_on_bottom_together(
            1280,
            720,
            FUSE_DECK_WIDTH,
            false,
            TOGETHER_SUB_PRACTICE,
            false,
            false,
            325.0 * 3.0,
            12.0 * 3.0,
        )
        .unwrap();
        assert!((35..=127).contains(&prac_players.0) && prac_players.1 <= 29);
        let prac_slot0 = touch_on_bottom_together(
            1280,
            720,
            FUSE_DECK_WIDTH,
            false,
            TOGETHER_SUB_PRACTICE,
            false,
            false,
            156.0 * 3.0,
            222.0 * 3.0,
        )
        .unwrap();
        assert!(prac_slot0.0 < 38 && prac_slot0.1 >= 198);

        // Exact 1:1 Lobby open-drawer touch mapping (`WEAPONS` button center `(160, 155)`)
        let drawer_wx = 213.33333_f32;
        let drawer_wy = 116.2 + (155.0 - 2.4) * 0.43;
        let drawer_hit = touch_on_bottom_together(
            1280,
            720,
            FUSE_DECK_WIDTH,
            false,
            TOGETHER_SUB_LOBBY,
            false,
            true,
            drawer_wx * 3.0,
            drawer_wy * 3.0,
        )
        .unwrap();
        assert!((drawer_hit.0 as i32 - 160).abs() <= 1 && (drawer_hit.1 as i32 - 155).abs() <= 1);

        // Exact 1:1 Gear Sets (`sub == 4`) closed-scroller & open-drawer touch mapping
        let gear_closed_hit = touch_on_bottom_together(
            1280,
            720,
            FUSE_DECK_WIDTH,
            false,
            TOGETHER_SUB_GEAR_SETS,
            false,
            false,
            213.33333 * 3.0,
            161.0 * 3.0,
        )
        .unwrap();
        assert!((gear_closed_hit.0 as i32 - 160).abs() <= 1 && (gear_closed_hit.1 as i32 - 121).abs() <= 1);

        let gear_open_wy = 107.0 + (194.0 - 2.4) * 0.47; // `POWERS` button center `(160, 194)`
        let gear_open_hit = touch_on_bottom_together(
            1280,
            720,
            FUSE_DECK_WIDTH,
            false,
            TOGETHER_SUB_GEAR_SETS,
            false,
            true,
            213.33333 * 3.0,
            gear_open_wy * 3.0,
        )
        .unwrap();
        assert!((gear_open_hit.0 as i32 - 160).abs() <= 1 && (gear_open_hit.1 as i32 - 194).abs() <= 1);

        // Centered Join-Room / Yes-No modal clicks on the right half must map onto the
        // centered 256x192 modal box rather than being hijacked by the hidden Connection List
        // card `[208..418, 46..174]` behind it.
        let wx = 260.0_f32;
        let wy = 155.0_f32;
        let u = wx / 426.66666;
        let v = wy / 240.0;
        let non_modal_hit = touch_on_bottom_together(
            1280,
            720,
            FUSE_DECK_WIDTH,
            false,
            TOGETHER_SUB_CONN_LIST,
            false,
            false,
            u * 1280.0,
            v * 720.0,
        )
        .unwrap();
        let modal_hit = touch_on_bottom_together(
            1280,
            720,
            FUSE_DECK_WIDTH,
            false,
            TOGETHER_SUB_CONN_LIST,
            true,
            false,
            u * 1280.0,
            v * 720.0,
        )
        .unwrap();
        // Centered modal `[85.33333..341.33333, 24..216]` maps `(260, 155)` to `(~218, ~163)`.
        // Hidden Connection List `[208..418, 46..174]` would map it to `(~79, ~166)` (wrong!).
        assert!((non_modal_hit.0 as i32 - 79).abs() <= 2);
        assert!((modal_hit.0 as i32 - 218).abs() <= 2);
        assert!((modal_hit.1 as i32 - 163).abs() <= 2);

        // Exact 1:1 Phase D Final Standings (`sub == 11`) touch mapping:
        // - Row 1 center `(160, 18)` -> `(224 + 152*0.62, 40 + 16*0.62)` = `(318.24, 49.92)`
        // - Row 6 center `(160, 180)` -> `(318.24, 150.36)`
        // - EXIT center `(81, 220)` -> `(318.25 + (81 - 160)*0.64, 171 + (220 - 205)*0.64)` = `(267.69, 180.6)`
        // - BATTLE AGAIN center `(238, 220)` -> `(368.17, 180.6)`
        for (wx, wy, exp_x, exp_y) in [
            (224.0 + (160.0 - 8.0) * 0.62, 40.0 + (18.0 - 2.0) * 0.62, 160_i32, 18_i32),
            (224.0 + (160.0 - 8.0) * 0.62, 40.0 + (180.0 - 2.0) * 0.62, 160, 180),
            (318.25 + (81.0 - 160.0) * 0.64, 171.0 + (220.0 - 205.0) * 0.64, 81, 220),
            (318.25 + (238.0 - 160.0) * 0.64, 171.0 + (220.0 - 205.0) * 0.64, 238, 220),
        ] {
            let hit = touch_on_bottom_together(
                1280,
                720,
                FUSE_DECK_WIDTH,
                false,
                TOGETHER_SUB_STANDINGS,
                false,
                false,
                wx * 3.0,
                wy * 3.0,
            )
            .expect("standings touch hit");
            assert!(
                (hit.0 as i32 - exp_x).abs() <= 1 && (hit.1 as i32 - exp_y).abs() <= 1,
                "standings touch ({wx},{wy}) expected ({exp_x},{exp_y}), got {hit:?}"
            );
        }

        // Modal confirmation dialog over Final Standings (`Exit?` / `Battle again?`) locks touch
        // strictly to the centered 256x192 modal card.
        let standings_modal_hit = touch_on_bottom_together(
            1280,
            720,
            FUSE_DECK_WIDTH,
            false,
            TOGETHER_SUB_STANDINGS,
            true,
            false,
            260.0 * 3.0,
            155.0 * 3.0,
        )
        .expect("standings modal hit");
        assert!((standings_modal_hit.0 as i32 - 218).abs() <= 2);
        assert!((standings_modal_hit.1 as i32 - 163).abs() <= 2);
    }

    #[test]
    fn f2_toggle_between_top_only_and_large_top_preserves_interpolation() {
        let flags = zakuro_gpu::Flags::default();
        let mut mem = zakuro_core::memory::Memory::new(false, 0x0400_0000);
        let mut ui = KiuUiState::new();
        // Enter active battle (`said != 0` -> `TopOnly`).
        let pre = ui.pre_frame(&flags, &mut mem, 1, false);
        let post = ui.post_frame(&flags, &mut mem, pre, false, true);
        assert_eq!(post.layout, ScreenLayout::TopOnly);

        // Press F2 (`toggle_bottom_pressed = true`) to switch TopOnly -> LargeTop.
        let pre_to_large = ui.pre_frame(&flags, &mut mem, 1, true);
        let post_to_large = ui.post_frame(&flags, &mut mem, pre_to_large, false, true);
        assert_eq!(post_to_large.layout, ScreenLayout::LargeTop);
        assert!(post_to_large.layout_changed);
        assert!(
            !post_to_large.reset_interpolation,
            "TopOnly -> LargeTop F2 toggle during battle must not reset interpolation"
        );

        // Press F2 again to switch LargeTop -> TopOnly.
        let pre_to_top = ui.pre_frame(&flags, &mut mem, 1, true);
        let post_to_top = ui.post_frame(&flags, &mut mem, pre_to_top, false, true);
        assert_eq!(post_to_top.layout, ScreenLayout::TopOnly);
        assert!(post_to_top.layout_changed);
        assert!(
            !post_to_top.reset_interpolation,
            "LargeTop -> TopOnly F2 toggle during battle must not reset interpolation"
        );
    }

    #[test]
    fn menu_transition_debounces_spurious_large_top_flash_but_allows_real_dual_screen_and_f2() {
        let flags = zakuro_gpu::Flags::default();
        let mut mem = zakuro_core::memory::Memory::new(false, 0x0400_0000);
        let mut ui = KiuUiState::new();

        // Start in ModeSelect.
        flags.on_mode.store(true, Ordering::Relaxed);
        let pre = ui.pre_frame(&flags, &mut mem, 0, false);
        assert!(pre.needs_frontend_gpu_sync(ui.layout, ui.together_sub, &mut mem));
        let post = ui.post_frame(&flags, &mut mem, pre, false, true);
        assert_eq!(post.layout, ScreenLayout::ModeSelect);

        // Leave ModeSelect with a 3-frame handoff gap (simulating `solo_pending_active` / unload)
        // while `bottom_blank` is false: must hold `TopOnly` and NEVER flash `LargeTop`.
        flags.on_mode.store(false, Ordering::Relaxed);
        for frame in 0..3 {
            let pre = ui.pre_frame(&flags, &mut mem, 0, false);
            let post = ui.post_frame(&flags, &mut mem, pre, false, true);
            assert_eq!(
                post.layout,
                ScreenLayout::TopOnly,
                "handoff frame {frame} must stay TopOnly, not flash LargeTop"
            );
        }

        // SoloHub latches on frame 3 -> switches directly from TopOnly to SoloHub.
        flags.on_solo.store(true, Ordering::Relaxed);
        let pre = ui.pre_frame(&flags, &mut mem, 0, false);
        let post = ui.post_frame(&flags, &mut mem, pre, false, true);
        assert_eq!(post.layout, ScreenLayout::SoloHub);

        // Now leave SoloHub into a genuine un-merged secondary menu (e.g. Vault / Options):
        // holds TopOnly during the 7-frame debounce window, then reveals UnifiedMenu on frame 8.
        flags.on_solo.store(false, Ordering::Relaxed);
        for _ in 0..7 {
            let pre = ui.pre_frame(&flags, &mut mem, 0, false);
            let post = ui.post_frame(&flags, &mut mem, pre, false, true);
            assert_eq!(post.layout, ScreenLayout::TopOnly);
        }
        let pre = ui.pre_frame(&flags, &mut mem, 0, false);
        let post = ui.post_frame(&flags, &mut mem, pre, false, true);
        assert_eq!(post.layout, ScreenLayout::UnifiedMenu);

        // Manual F2 on UnifiedMenu switches immediately to classic LargeTop and back again.
        let pre_u_f2 = ui.pre_frame(&flags, &mut mem, 0, true);
        let post_u_f2 = ui.post_frame(&flags, &mut mem, pre_u_f2, false, true);
        assert_eq!(post_u_f2.layout, ScreenLayout::LargeTop);
        let pre_u_f2_back = ui.pre_frame(&flags, &mut mem, 0, true);
        let post_u_f2_back = ui.post_frame(&flags, &mut mem, pre_u_f2_back, false, true);
        assert_eq!(post_u_f2_back.layout, ScreenLayout::UnifiedMenu);

        // Re-enter SoloHub and verify manual F2 (`toggle_bottom_pressed`) bypasses debounce immediately.
        flags.on_solo.store(true, Ordering::Relaxed);
        let pre = ui.pre_frame(&flags, &mut mem, 0, false);
        let post = ui.post_frame(&flags, &mut mem, pre, false, true);
        assert_eq!(post.layout, ScreenLayout::SoloHub);

        let pre_f2 = ui.pre_frame(&flags, &mut mem, 0, true);
        let post_f2 = ui.post_frame(&flags, &mut mem, pre_f2, false, true);
        assert_eq!(post_f2.layout, ScreenLayout::LargeTop);
    }

    #[test]
    fn read_guest_movie_active_detects_moflex_player_states() {
        use zakuro_core::memory::{MemoryState, Permission};
        let mut mem = Memory::new(false, 64 * 1024 * 1024);
        mem.map(0x00D4_0000, 0x2000_0000, 0x0002_0000, Permission::RW, MemoryState::Private);
        mem.map(0x1400_0000, 0x2002_0000, 0x0001_0000, Permission::RW, MemoryState::Private);

        assert!(!read_guest_movie_active(&mut mem));

        let owner = 0x1400_1000u32;
        let decoder = 0x1400_2000u32;
        mem.write_bytes(0x00D4_9450, &owner.to_le_bytes());
        mem.write_bytes(owner, &decoder.to_le_bytes());
        mem.write_bytes(owner + 0x14, &0u32.to_le_bytes());
        mem.write_bytes(decoder + 0xEC, &2u32.to_le_bytes());
        assert!(read_guest_movie_active(&mut mem));

        // Stopping flag at owner+0x14 disables movie-active detection.
        mem.write_bytes(owner + 0x14, &1u32.to_le_bytes());
        assert!(!read_guest_movie_active(&mut mem));

        // Idle dec_state (0) disables movie-active detection.
        mem.write_bytes(owner + 0x14, &0u32.to_le_bytes());
        mem.write_bytes(decoder + 0xEC, &0u32.to_le_bytes());
        assert!(!read_guest_movie_active(&mut mem));
    }

    #[test]
    fn sbs_and_half_sbs_touch_maps_both_halves_across_all_merged_menus() {
        use zakuro_gpu::{stereo_unmap_pointer, Stereo, StereoMode};
        // All 7 KIU 16:9 merged menus + FuseSplitDeck
        let cases = [
            (ScreenLayout::FiendsCauldron, 0u8, 0u8, 0.05_f32, 0.90_f32), // Back button
            (ScreenLayout::ChapterSelect, 0, 0, 0.50, 0.72),
            (ScreenLayout::ModeSelect, 0, 0, 0.50, 0.50),
            (ScreenLayout::SoloHub, 0, 0, 0.50, 0.6875),
            (ScreenLayout::FileSelect, 0, 0, 0.50, 0.72),
            (ScreenLayout::WeaponSelect, 1, 0, 0.25, 0.65),
            (ScreenLayout::Pause, 0, 2, 0.50, 0.50),
            (ScreenLayout::NewFileProfile, 0, 1, 0.78, 0.30),
            (ScreenLayout::NewFileProfile, 0, 2, 0.78, 0.45),
            (ScreenLayout::FuseSplitDeck, 0, 0, 0.75, 0.70),
        ];
        let sbs = Stereo { mode: StereoMode::SideBySide, swap: false };
        let hsbs = Stereo { mode: StereoMode::HalfSideBySide, swap: false };

        for (layout, wsub, psub, u, v) in cases {
            // Baseline single-eye 1920x1080 click
            let expected = touch_on_bottom(1920, 1080, TOP_WIDTH, false, layout, wsub, psub, u * 1920.0, v * 1080.0)
                .unwrap_or_else(|| panic!("expected baseline hit for {layout:?}"));

            // Full SBS 3840x1200 (2x 1920x1200): 16:9 stage sits at y = 60..1140 inside each 1920-wide half.
            let sx = u * 1920.0;
            let sy = 60.0 + v * 1080.0;
            for eye_offset in [0.0_f32, 1920.0] {
                let (ew, eh, ex, ey) = stereo_unmap_pointer(3840, 1200, sbs, eye_offset + sx, sy);
                let hit = touch_on_bottom(ew, eh, TOP_WIDTH, false, layout, wsub, psub, ex, ey)
                    .unwrap_or_else(|| panic!("SBS hit missing for {layout:?} offset {eye_offset}"));
                assert_eq!(hit, expected, "SBS mismatch for {layout:?} offset {eye_offset}");
            }

            // Half-SBS 1920x1080: each eye squeezed to 960x1080 at x = 0..960 and 960..1920.
            let hx = u * 960.0;
            let hy = v * 1080.0;
            for eye_offset in [0.0_f32, 960.0] {
                let (ew, eh, ex, ey) = stereo_unmap_pointer(1920, 1080, hsbs, eye_offset + hx, hy);
                let hit = touch_on_bottom(ew, eh, TOP_WIDTH, false, layout, wsub, psub, ex, ey)
                    .unwrap_or_else(|| panic!("Half-SBS hit missing for {layout:?} offset {eye_offset}"));
                assert_eq!(hit, expected, "Half-SBS mismatch for {layout:?} offset {eye_offset}");
            }
        }
    }

    #[test]
    fn new_file_profile_state_detection_and_no_false_positives() {
        let mut ui = KiuUiState::new();
        let flags = Flags::default();
        let mut mem = Memory::new(false, 64 * 1024 * 1024);

        // Normal FileSelect never false-triggers NewFileProfile
        flags.on_file_select.store(true, Ordering::Relaxed);
        let pre = ui.pre_frame(&flags, &mut mem, 0, false);
        let post = ui.post_frame(&flags, &mut mem, pre, false, true);
        assert_eq!(post.layout, ScreenLayout::FileSelect);
        assert_eq!(post.profile_state, None);

        // Normal ModeSelect and SoloHub never false-trigger NewFileProfile
        flags.on_file_select.store(false, Ordering::Relaxed);
        flags.on_mode.store(true, Ordering::Relaxed);
        let pre = ui.pre_frame(&flags, &mut mem, 0, false);
        let post = ui.post_frame(&flags, &mut mem, pre, false, true);
        assert_eq!(post.layout, ScreenLayout::ModeSelect);
        assert_eq!(post.profile_state, None);

        flags.on_mode.store(false, Ordering::Relaxed);
        flags.on_solo.store(true, Ordering::Relaxed);
        let pre = ui.pre_frame(&flags, &mut mem, 0, false);
        let post = ui.post_frame(&flags, &mut mem, pre, false, true);
        assert_eq!(post.layout, ScreenLayout::SoloHub);
        assert_eq!(post.profile_state, None);

        // Transition into NewFileProfile (sub 1 = Yes/No Confirmation)
        flags.on_solo.store(false, Ordering::Relaxed);
        flags.on_profile.store(true, Ordering::Release);
        flags.profile_sub.store(1, Ordering::Relaxed);
        let pre = ui.pre_frame(&flags, &mut mem, 0, false);
        assert!(!pre.in_play);
        let post = ui.post_frame(&flags, &mut mem, pre, false, true);
        assert_eq!(post.layout, ScreenLayout::NewFileProfile);
        assert!(post.layout_changed);
        assert_eq!(post.profile_state, Some(1));

        // Transition sub 1 -> sub 2 (Birthday Entry) updates profile_sub & resets interpolation
        flags.profile_sub.store(2, Ordering::Relaxed);
        let pre = ui.pre_frame(&flags, &mut mem, 0, false);
        let post = ui.post_frame(&flags, &mut mem, pre, false, true);
        assert_eq!(post.layout, ScreenLayout::NewFileProfile);
        assert_eq!(post.profile_state, Some(2));
        assert!(post.reset_interpolation);
        assert_eq!(ui.profile_sub, 2);

        // Fallback when supports_merged_hubs is false -> LargeTop
        let pre_fb = ui.pre_frame(&flags, &mut mem, 0, false);
        let post_fb = ui.post_frame(&flags, &mut mem, pre_fb, false, false);
        assert_eq!(post_fb.layout, ScreenLayout::LargeTop);

        // Battle overrides NewFileProfile cleanly (never leaks into gameplay)
        let pre_b = ui.pre_frame(&flags, &mut mem, GAME_FLYING, false);
        let post_b = ui.post_frame(&flags, &mut mem, pre_b, false, true);
        assert_eq!(post_b.layout, ScreenLayout::TopOnly);
        assert_eq!(post_b.profile_state, None);
    }

    #[test]
    fn new_file_profile_yes_no_and_birthday_touch_maps_exact_1to1_2d_and_stereo() {
        use zakuro_gpu::{stereo_unmap_pointer, Stereo, StereoMode};
        let mut ui = KiuUiState::new();
        ui.layout = ScreenLayout::NewFileProfile;

        // 1. Sub 1 (Profile Yes/No): YES pill center (187, 55), NO pill center (134, 163), Back (27, 219)
        ui.profile_sub = 1;
        let to_720 = |wx: f32, wy: f32| (wx * 3.0, wy * 3.0);
        let yes_wx = zakuro_gpu::raster::PROFILE_YN_CENTER_X + (187.0 - 160.0) * zakuro_gpu::raster::PROFILE_YN_SCALE;
        let yes_wy = zakuro_gpu::raster::PROFILE_YN_CENTER_Y + (55.0 - 109.0) * zakuro_gpu::raster::PROFILE_YN_SCALE;
        let (yx, yy) = to_720(yes_wx, yes_wy);
        let yes_hit = ui.touch(1280, 720, FUSE_DECK_WIDTH, false, yx, yy).expect("YES hit");
        assert!((yes_hit.0 as i32 - 187).abs() <= 1 && (yes_hit.1 as i32 - 55).abs() <= 1, "YES hit={yes_hit:?}");

        let no_wx = zakuro_gpu::raster::PROFILE_YN_CENTER_X + (134.0 - 160.0) * zakuro_gpu::raster::PROFILE_YN_SCALE;
        let no_wy = zakuro_gpu::raster::PROFILE_YN_CENTER_Y + (163.0 - 109.0) * zakuro_gpu::raster::PROFILE_YN_SCALE;
        let (nx, ny) = to_720(no_wx, no_wy);
        let no_hit = ui.touch(1280, 720, FUSE_DECK_WIDTH, false, nx, ny).expect("NO hit");
        assert!((no_hit.0 as i32 - 134).abs() <= 1 && (no_hit.1 as i32 - 163).abs() <= 1, "NO hit={no_hit:?}");

        // Bottom-left Back arrow maps to native (27, 219)
        assert_eq!(ui.touch(1280, 720, FUSE_DECK_WIDTH, false, 26.0 * 3.0, 219.0 * 3.0), Some((27, 219)));
        // Clicking the left Profile Card produces no accidental touch
        assert_eq!(ui.touch(1280, 720, FUSE_DECK_WIDTH, false, 110.0 * 3.0, 100.0 * 3.0), None);

        // 2. Sub 2 (Birthday Entry): Month Up (112, 65), Day Up (208, 65), Cancel (50, 224), Confirm (270, 224)
        ui.profile_sub = 2;
        let sbs = Stereo { mode: StereoMode::SideBySide, swap: false };
        let hsbs = Stereo { mode: StereoMode::HalfSideBySide, swap: false };
        for (target_x, target_y) in [(112u16, 65u16), (112, 175), (208, 65), (208, 175), (50, 224), (270, 224)] {
            let wx = zakuro_gpu::raster::PROFILE_CARD_X
                + (target_x as f32 / 320.0) * zakuro_gpu::raster::PROFILE_CARD_W;
            let wy = zakuro_gpu::raster::PROFILE_CARD_Y
                + (target_y as f32 / 240.0) * zakuro_gpu::raster::PROFILE_CARD_H;
            let u = wx / FUSE_DECK_WIDTH;
            let v = wy / 240.0;

            let hit_720 = ui.touch(1280, 720, FUSE_DECK_WIDTH, false, u * 1280.0, v * 720.0)
                .expect("Birthday 720p hit");
            assert!(
                (hit_720.0 as i32 - target_x as i32).abs() <= 1 && (hit_720.1 as i32 - target_y as i32).abs() <= 1,
                "Birthday 720p target ({target_x},{target_y}) got {hit_720:?}"
            );

            // Full SBS 3840x1200 (both eyes)
            for eye_offset in [0.0_f32, 1920.0] {
                let (ew, eh, ex, ey) = stereo_unmap_pointer(3840, 1200, sbs, eye_offset + u * 1920.0, 60.0 + v * 1080.0);
                let hit_sbs = ui.touch(ew, eh, FUSE_DECK_WIDTH, false, ex, ey).expect("Birthday SBS hit");
                assert_eq!(hit_sbs, hit_720);
            }
            // Half-SBS 1920x1080 (both eyes)
            for eye_offset in [0.0_f32, 960.0] {
                let (ew, eh, ex, ey) = stereo_unmap_pointer(1920, 1080, hsbs, eye_offset + u * 960.0, v * 1080.0);
                let hit_hsbs = ui.touch(ew, eh, FUSE_DECK_WIDTH, false, ex, ey).expect("Birthday Half-SBS hit");
                assert_eq!(hit_hsbs, hit_720);
            }
        }
        // Left Profile Card remains non-touchable during Birthday Entry
        assert_eq!(ui.touch(1280, 720, FUSE_DECK_WIDTH, false, 117.0 * 3.0, 102.0 * 3.0), None);
    }

    #[test]
    fn how_to_play_guest_detection_and_skip_pulse_state_machine() {
        use zakuro_core::memory::{MemoryRegion, MemoryState, Permission};

        let mut mem = Memory::new(false, 64 * 1024 * 1024);
        // Unmapped / uninitialized GameInfo guard -> None
        assert_eq!(read_guest_how_to_play(&mut mem), None);

        let b_guard = mem.phys.allocate(MemoryRegion::Application, 0x1000).unwrap();
        mem.map(0x00D6_3000, b_guard.addr, 0x1000, Permission::RW, MemoryState::Private);
        let b_stale = mem.phys.allocate(MemoryRegion::Application, 0x1000).unwrap();
        mem.map(0x00EB_9000, b_stale.addr, 0x1000, Permission::RW, MemoryState::Private);
        let b_live = mem.phys.allocate(MemoryRegion::Application, 0x1000).unwrap();
        mem.map(0x00EB_B000, b_live.addr, 0x1000, Permission::RW, MemoryState::Private);

        let stage_mgr = 0x00EB_7858u32;
        let live_flags_addr = stage_mgr + KIU_GAME_STAGE_FLAGS_OFFSET; // 0x00EB_B778
        mem.write_bytes(KIU_GAME_STAGE_MGR_GLOBAL, &stage_mgr.to_le_bytes());

        // Zeroed GameInfo guard -> None even if live stage word is set
        mem.write_bytes(live_flags_addr, &0x0001_4000u32.to_le_bytes());
        assert_eq!(read_guest_how_to_play(&mut mem), None);

        // Set GameInfo init guard (0x00D6_36B8) but no HowToPlay flag on live +0x3F20 -> None,
        // EVEN when stale `0x00EB_9770` (+0x1F18) still has `0x4000` left over from watching
        // the Together Mode initial tutorial or standalone How-to-Play!
        mem.write_bytes(0x00D6_36B8, &1u32.to_le_bytes());
        mem.write_bytes(0x00EB_9770, &0x0000_4000u32.to_le_bytes());
        mem.write_bytes(live_flags_addr, &0x0000_0000u32.to_le_bytes());
        assert_eq!(
            read_guest_how_to_play(&mut mem),
            None,
            "stale 0x00EB_9770 (+0x1F18) must NEVER trigger How-to-Play once live +0x3F20 is 0"
        );
        mem.write_bytes(live_flags_addr, &0x0000_0200u32.to_le_bytes());
        assert_eq!(read_guest_how_to_play(&mut mem), None);

        // Standalone How-to-Play (0x4000 on live +0x3F20)
        mem.write_bytes(live_flags_addr, &0x0000_4000u32.to_le_bytes());
        assert_eq!(read_guest_how_to_play(&mut mem), Some(HowToPlayMode::Standalone));

        // Mandatory first-time How-to-Play before Chapter 1 (0x14000 on live +0x3F20)
        mem.write_bytes(live_flags_addr, &0x0001_4000u32.to_le_bytes());
        assert_eq!(read_guest_how_to_play(&mut mem), Some(HowToPlayMode::FirstTimeIntro));

        let mut ui = KiuUiState::new();
        let flags = Flags::default();
        // Even before big_portrait fires, FirstTimeIntro stays cleanly in TopOnly (no LargeTop flash!)
        let pre = ui.pre_frame(&flags, &mut mem, 0, false);
        assert_eq!(pre.how_to_play, Some(HowToPlayMode::FirstTimeIntro));
        assert!(!pre.bottom_shown);
        let post = ui.post_frame(&flags, &mut mem, pre, false, true);
        assert_eq!(post.layout, ScreenLayout::TopOnly);
        assert_eq!(post.how_to_play, Some(HowToPlayMode::FirstTimeIntro));

        // Requesting skip arms pulsed START injection (6 frames ON, 6 frames OFF)
        assert!(ui.request_how_to_play_skip());
        let pulses: Vec<bool> = (0..18).map(|_| ui.poll_how_to_play_skip_start()).collect();
        assert!(pulses.iter().any(|&p| p), "must emit START high frames");
        assert!(pulses.iter().any(|&p| !p), "must emit START low frames for rising-edge re-triggers");

        // Exiting How-to-Play zeroes live +0x3F20 (even if stale 0x00EB_9770 stays 0x14000) ->
        // clears how_to_play and stops skip pulses immediately!
        mem.write_bytes(0x00EB_9770, &0x0001_4000u32.to_le_bytes());
        mem.write_bytes(live_flags_addr, &0u32.to_le_bytes());
        let pre_ch1 = ui.pre_frame(&flags, &mut mem, GAME_FLYING, false);
        assert_eq!(pre_ch1.how_to_play, None);
        assert_eq!(ui.how_to_play_skip_frames, 0);
        assert!(!ui.poll_how_to_play_skip_start());
        assert!(!ui.request_how_to_play_skip());
    }

    #[test]
    fn menu_hover_mailbox_packs_unpacks_and_clamps() {
        // Inactive always packs to 0 regardless of coordinates or flags.
        assert_eq!(
            pack_menu_hover(MenuHoverMailbox {
                x: 160,
                y: 120,
                active: false,
                clicking: true,
                frontend_safe: true,
                seq: 17,
            }),
            0
        );
        assert_eq!(unpack_menu_hover(0), MenuHoverMailbox::default());

        let h = MenuHoverMailbox {
            x: 270,
            y: 195,
            active: true,
            clicking: false,
            frontend_safe: true,
            seq: 42,
        };
        let packed = pack_menu_hover(h);
        assert_ne!(packed & MENU_HOVER_FLAG_ACTIVE, 0);
        assert_eq!(packed & MENU_HOVER_FLAG_CLICKING, 0);
        assert_ne!(packed & MENU_HOVER_FLAG_FRONTEND_SAFE, 0);
        assert_eq!(unpack_menu_hover(packed), h);

        // Out-of-range coordinates clamp to bottom-screen bounds (319, 239).
        let clamped = unpack_menu_hover(pack_menu_hover(MenuHoverMailbox {
            x: 999,
            y: 500,
            active: true,
            clicking: true,
            frontend_safe: false,
            seq: 63,
        }));
        assert_eq!(clamped.x, 319);
        assert_eq!(clamped.y, 239);
        assert!(clamped.active);
        assert!(clamped.clicking);
        assert!(!clamped.frontend_safe);
        assert_eq!(clamped.seq, 63);
    }

    #[test]
    fn menu_hover_frontend_safe_excludes_battle_title_cauldron_and_pause() {
        assert!(!menu_hover_frontend_safe(ScreenLayout::TopOnly, false));
        assert!(!menu_hover_frontend_safe(ScreenLayout::FiendsCauldron, false));
        assert!(!menu_hover_frontend_safe(ScreenLayout::Pause, false));
        assert!(!menu_hover_frontend_safe(ScreenLayout::LargeTop, true));
        assert!(!menu_hover_frontend_safe(ScreenLayout::ModeSelect, true));

        for layout in [
            ScreenLayout::FileSelect,
            ScreenLayout::ModeSelect,
            ScreenLayout::SoloHub,
            ScreenLayout::ChapterSelect,
            ScreenLayout::WeaponSelect,
            ScreenLayout::FuseSplitDeck,
            ScreenLayout::LargeTop,
        ] {
            assert!(
                menu_hover_frontend_safe(layout, false),
                "{layout:?} should allow safe frontend hover"
            );
        }
    }

    #[test]
    fn together_menu_manager_live_detection_holdover_and_inband_sync() {
        use zakuro_core::memory::{MemoryState, Permission};
        let mut ui = KiuUiState::new();
        let flags = Flags::default();
        let mut mem = Memory::new(false, 64 * 1024 * 1024);
        mem.map(0x00D6_0000, 0x2000_0000, 0x0020_0000, Permission::RW, MemoryState::Private);
        mem.map(0x1400_0000, 0x2020_0000, 0x0010_0000, Permission::RW, MemoryState::Private);

        let write_u32 = |m: &mut Memory, addr: u32, v: u32| {
            m.write_bytes(addr, &v.to_le_bytes());
        };
        let scene_ptr = 0x1400_1000u32;
        let menu_ptr = 0x1400_2000u32;
        write_u32(&mut mem, 0x00E6_F98C, scene_ptr);
        write_u32(&mut mem, scene_ptr + 0x0C, menu_ptr);

        // Background archive preloader (`0x00E6_CECC = 4` ModeSelect) changes ~14 frames early
        // while `MenuManager+0x72C` is STILL `15` (Together Root) during fade-out!
        mem.write_bytes(0x00E6_CEB4, b"040_m/dl");
        write_u32(&mut mem, 0x00E6_CECC, 4);
        write_u32(&mut mem, menu_ptr + 0x72C, 15);
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_ROOT));

        // Connection List (`55`), Mode Select (`28`), Lobby (`32` + UDS), Gear Sets (`32`), Rules (`31`), Players (`33`), Bonus (`34`):
        write_u32(&mut mem, menu_ptr + 0x72C, 55);
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_CONN_LIST));
        write_u32(&mut mem, menu_ptr + 0x72C, 28);
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_MODE_SELECT));
        write_u32(&mut mem, menu_ptr + 0x72C, 31);
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_RULES));
        write_u32(&mut mem, menu_ptr + 0x72C, 33);
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_PLAYERS));
        write_u32(&mut mem, menu_ptr + 0x72C, 34);
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_BONUS));
        write_u32(&mut mem, menu_ptr + 0x72C, 32);
        write_u32(&mut mem, 0x00DB_7B40, 0);
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_GEAR_SETS));
        write_u32(&mut mem, 0x00DB_7B40, 0x1430_5C64);
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_LOBBY));

        // Non-Together menus (`4` ModeSelect, `43` WeaponList, `18` Powers) return `None` immediately!
        for non_together in [4u32, 18, 43] {
            write_u32(&mut mem, menu_ptr + 0x72C, non_together);
            assert_eq!(read_guest_together_state(&mut mem), None);
        }

        // Frame N rasterized with `sub = 0` (`together_rendered_sub = 0`) while guest RAM switches
        // to `sub = 1` mid-frame -> `post_frame()` MUST present `sub = 0` (matching Frame N's pixels)!
        write_u32(&mut mem, menu_ptr + 0x72C, 15);
        let pre = ui.pre_frame(&flags, &mut mem, 0, false);
        assert!(pre.together_menu && pre.together_sub == TOGETHER_SUB_ROOT);
        assert!(pre.needs_together_gpu_sync(ui.layout, ui.together_sub, &mut mem));
        flags.together_rendered_sub.store(TOGETHER_SUB_ROOT, Ordering::Relaxed);
        flags.together_rendered_active.store(true, Ordering::Relaxed);
        flags.together_rendered_valid.store(true, Ordering::Release);
        write_u32(&mut mem, menu_ptr + 0x72C, 55); // mid-frame switch to ConnList!
        let post = ui.post_frame(&flags, &mut mem, pre, false, true);
        assert_eq!(post.layout, ScreenLayout::Together);
        assert_eq!(post.together_state, Some((TOGETHER_SUB_ROOT, 0)));

        // Leaving Together into ModeSelect black loading frames (`MenuManager = 4`, `on_mode = false`):
        // MUST hold `ScreenLayout::Together` with safe native passthrough `(TOGETHER_SUB_ROOT, 0)`
        // instead of flashing `ScreenLayout::LargeTop`, and MUST NOT clobber `gpu_flags.on_together_menu`!
        write_u32(&mut mem, menu_ptr + 0x72C, 4);
        flags.together_rendered_active.store(false, Ordering::Relaxed);
        let pre_load = ui.pre_frame(&flags, &mut mem, 0, false);
        let post_load = ui.post_frame(&flags, &mut mem, pre_load, false, true);
        assert_eq!(post_load.layout, ScreenLayout::Together);
        assert_eq!(post_load.together_state, Some((TOGETHER_SUB_ROOT, 0)));

        // The instant `on_mode` latches on Frame 0 of ModeSelect, switch immediately!
        flags.on_mode.store(true, Ordering::Relaxed);
        let pre_mode = ui.pre_frame(&flags, &mut mem, 0, false);
        let post_mode = ui.post_frame(&flags, &mut mem, pre_mode, false, true);
        assert_eq!(post_mode.layout, ScreenLayout::ModeSelect);
        assert_eq!(ui.together_hold, 0);

        // Steady-state 3D Match HUD does NOT stall `gpu_thread` (`needs_together_gpu_sync == false`).
        flags.on_mode.store(false, Ordering::Relaxed);
        let online_mgr = 0x00E1_76F0u32;
        write_u32(&mut mem, KIU_ONLINE_MGR_GLOBAL, online_mgr);
        write_u32(&mut mem, online_mgr + KIU_ONLINE_MGR_INIT_OFFSET, 1);
        write_u32(&mut mem, scene_ptr + 0x0C, 0);
        write_u32(&mut mem, 0x00EE_30A8, 0x101);
        write_u32(&mut mem, 0x00EE_3158, 1);
        write_u32(&mut mem, 0x00EE_3288, 0x10);
        let pre_m = ui.pre_frame(&flags, &mut mem, 0, false);
        assert!(!pre_m.needs_together_gpu_sync(ScreenLayout::Together, TOGETHER_SUB_MATCH_HUD, &mut mem));
        let post_m = ui.post_frame(&flags, &mut mem, pre_m, false, true);
        assert_eq!(post_m.layout, ScreenLayout::Together);
        assert_eq!(post_m.together_state, Some((TOGETHER_SUB_MATCH_HUD, 0)));

        // Dedicated team-bar toggle (`Tab` / `D-Pad Up` / `H`) flips `together_hide_teams`
        // without triggering Solo `LargeTop` bottom-screen fallback.
        assert!(ui.toggle_pause_bottom());
        assert!(ui.together_hide_teams);
        assert_eq!(ui.effective_together_state(), (TOGETHER_SUB_MATCH_HUD, 1));
        assert!(ui.toggle_pause_bottom());
        assert!(!ui.together_hide_teams);
        assert_eq!(ui.effective_together_state(), (TOGETHER_SUB_MATCH_HUD, 0));

        // Meanwhile `F2` / `R3` (`toggle_bottom_pressed = true`) keeps working everywhere as
        // the classic dual-screen (`LargeTop`) escape hatch.
        let pre_classic = ui.pre_frame(&flags, &mut mem, 0, true);
        assert!(ui.bottom.menu_override);
        let post_classic = ui.post_frame(&flags, &mut mem, pre_classic, false, true);
        assert_eq!(post_classic.layout, ScreenLayout::LargeTop);
    }

    #[test]
    fn multiplayer_nickname_syncs_and_restores_save_name() {
        use zakuro_core::memory::{MemoryState, Permission};
        let mut ui = KiuUiState::new();
        let mut mem = Memory::new(false, 64 * 1024 * 1024);
        mem.map(0x00D6_0000, 0x2000_0000, 0x0010_0000, Permission::RW, MemoryState::Private);
        mem.map(0x1400_0000, 0x2010_0000, 0x0001_0000, Permission::RW, MemoryState::Private);

        let online_mgr = 0x00E1_76F0u32;
        let init_addr = online_mgr + KIU_ONLINE_MGR_INIT_OFFSET;
        let goco_addr = online_mgr + 0xCC; // Embedded GocoManager — MUST NEVER be overwritten!
        let profile_slot = online_mgr + KIU_ONLINE_MGR_PROFILE_OFFSET;
        let online_profile = 0x1400_1000u32;
        let name_addr = online_profile + KIU_ONLINE_PROFILE_NAME_OFFSET;

        let read_22 = |m: &mut Memory, addr: u32| -> [u8; 22] {
            let mut out = [0u8; 22];
            m.read_bytes(addr, &mut out);
            out
        };

        // Sentinel GocoManager vtable/allocator bytes at `online_mgr + 0xCC`.
        let goco_sentinel: [u8; 22] = [
            0xE0, 0x15, 0xD2, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x20, 0x00, 0x14, 0x00, 0x00, 0x00, 0x00,
            0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF,
        ];
        mem.write_bytes(goco_addr, &goco_sentinel);

        // OnlineManager pointer registered, but Together Mode not yet initialized (`init == 0`).
        mem.write_bytes(KIU_ONLINE_MGR_GLOBAL, &online_mgr.to_le_bytes());
        mem.write_bytes(profile_slot, &online_profile.to_le_bytes());
        let orig_player = encode_mp_name_utf16le("Player1").unwrap();
        mem.write_bytes(name_addr, &orig_player);
        ui.sync_multiplayer_nickname(&mut mem, "FoxBox");
        assert_eq!(read_22(&mut mem, name_addr), orig_player, "must not overwrite before Together init");
        assert_eq!(read_22(&mut mem, goco_addr), goco_sentinel, "GocoManager must never be touched");

        // Entering Together Mode sets `init = 1` and allocates `OnlineProfile*` at `+0x168`.
        mem.write_bytes(init_addr, &1u32.to_le_bytes());
        ui.sync_multiplayer_nickname(&mut mem, "FoxBox");
        assert_eq!(read_22(&mut mem, name_addr), encode_mp_name_utf16le("FoxBox").unwrap());
        assert_eq!(read_22(&mut mem, goco_addr), goco_sentinel, "GocoManager must remain intact");

        // Names longer than 10 chars clamp cleanly to 10 UTF-16LE code units + NUL at +20..+22.
        ui.sync_multiplayer_nickname(&mut mem, "Palutena12345");
        let clamped = read_22(&mut mem, name_addr);
        assert_eq!(clamped, encode_mp_name_utf16le("Palutena12").unwrap());
        assert_eq!(&clamped[20..22], &[0, 0]);

        // Clearing the nickname restores the snapshotted save-file name.
        ui.sync_multiplayer_nickname(&mut mem, "   ");
        assert_eq!(read_22(&mut mem, name_addr), orig_player);

        // Leaving Together Mode (`init == 0` / `profile == 0`) resets the snapshot so a different
        // save slot loaded later captures its own save name cleanly.
        mem.write_bytes(init_addr, &0u32.to_le_bytes());
        mem.write_bytes(profile_slot, &0u32.to_le_bytes());
        ui.sync_multiplayer_nickname(&mut mem, "DarkPit");
        let orig_pit = encode_mp_name_utf16le("Pit").unwrap();
        mem.write_bytes(name_addr, &orig_pit);
        mem.write_bytes(profile_slot, &online_profile.to_le_bytes());
        mem.write_bytes(init_addr, &1u32.to_le_bytes());
        ui.sync_multiplayer_nickname(&mut mem, "Viridi");
        assert_eq!(read_22(&mut mem, name_addr), encode_mp_name_utf16le("Viridi").unwrap());
        ui.sync_multiplayer_nickname(&mut mem, "");
        assert_eq!(read_22(&mut mem, name_addr), orig_pit);
        assert_eq!(read_22(&mut mem, goco_addr), goco_sentinel);
    }

    #[cfg(any(debug_assertions, feature = "dev-tools"))]
    #[test]
    fn debug_step_chapter_segment_steps_and_bounds_checks() {
        use zakuro_core::memory::{MemoryState, Permission};
        let mut mem = Memory::new(false, 64 * 1024 * 1024);
        // Map BSS globals (0x00D6_0000..0x00D7_0000) and mock heap objects (0x0800_0000..0x0801_0000).
        mem.map(0x00D6_0000, 0x2000_0000, 0x0001_0000, Permission::RW, MemoryState::Private);
        mem.map(0x0800_0000, 0x2001_0000, 0x0001_0000, Permission::RW, MemoryState::Private);

        let stage_mgr: u32 = 0x0800_1000;
        let game_info: u32 = 0x0800_2000;
        mem.write_bytes(0x00D6_35E0, &stage_mgr.to_le_bytes());
        mem.write_bytes(0x00D6_36B4, &game_info.to_le_bytes());

        // Ch 1 Air: (ch=0, type=0, id=-1, area=0), exit=-1, stage_flags=8 (ShootStage).
        let set_cur = |mem: &mut Memory, ch: i8, ty: i8, id: i32, area: u32, flags: u32| {
            mem.write_bytes(stage_mgr + 0xE8, &[0xFF]);
            mem.write_bytes(game_info + 0x1EFC, &[ch as u8, ty as u8, 0, 0]);
            mem.write_bytes(game_info + 0x1F00, &id.to_le_bytes());
            mem.write_bytes(game_info + 0x1F04, &area.to_le_bytes());
            mem.write_bytes(game_info + 0x3F20, &flags.to_le_bytes());
        };

        // Seed PlayerInfo at `game_info + 0x2008`: Pit (`fighter_id = 0`), weapon_id = 25 (class 2),
        // starting in Air (`archetype = 2 + 9 = 11`, `stage_type = 0`).
        mem.write_bytes(game_info + 0x2008, &0i16.to_le_bytes());
        mem.write_bytes(game_info + 0x200C, &[11u8, 25u8, 0u8, 0u8]);

        // Already at first segment (Ch 1 Air): F6 (-1) must fail and leave +0xE8 == 0xFF.
        set_cur(&mut mem, 0, 0, -1, 0, 8);
        assert!(debug_step_chapter_segment(&mut mem, -1).is_err());
        assert_eq!(mem.peek32(stage_mgr + 0xE8) & 0xFF, 0xFF);

        // F7 (+1) from Ch 1 Air -> Land writes 8 and switches PlayerInfo archetype 11 -> 2, stage_type 0 -> 1.
        let msg = debug_step_chapter_segment(&mut mem, 1).unwrap();
        assert_eq!(msg, "[DEV] Ch 1: Air -> Land (2/3)");
        assert_eq!(mem.peek32(stage_mgr + 0xE8) & 0xFF, 8);
        assert_eq!(mem.peek32(game_info + 0x200C) & 0xFF, 2);
        assert_eq!((mem.peek32(game_info + 0x200C) >> 16) & 0xFF, 1);

        // Second press while transition pending (+0xE8 != -1) is rejected.
        assert!(debug_step_chapter_segment(&mut mem, 1).is_err());

        // F6 (-1) from Ch 1 Land -> Air writes 9 and switches PlayerInfo archetype 2 -> 11, stage_type 1 -> 0.
        set_cur(&mut mem, 0, 1, -1, 0, 0);
        let msg = debug_step_chapter_segment(&mut mem, -1).unwrap();
        assert_eq!(msg, "[DEV] Ch 1: Land -> Air (1/3)");
        assert_eq!(mem.peek32(stage_mgr + 0xE8) & 0xFF, 9);
        assert_eq!(mem.peek32(game_info + 0x200C) & 0xFF, 11);
        assert_eq!((mem.peek32(game_info + 0x200C) >> 16) & 0xFF, 0);

        // F7 (+1) from Ch 1 Land -> Boss writes 8 and sets Land/Boss archetype 2, stage_type 1.
        set_cur(&mut mem, 0, 1, -1, 0, 0);
        let msg = debug_step_chapter_segment(&mut mem, 1).unwrap();
        assert_eq!(msg, "[DEV] Ch 1: Land -> Boss (3/3)");
        assert_eq!(mem.peek32(stage_mgr + 0xE8) & 0xFF, 8);
        assert_eq!(mem.peek32(game_info + 0x200C) & 0xFF, 2);
        assert_eq!((mem.peek32(game_info + 0x200C) >> 16) & 0xFF, 1);

        // Already at last segment (Ch 1 Boss): F7 (+1) must fail.
        set_cur(&mut mem, 0, 1, 0, 0, 0);
        assert!(debug_step_chapter_segment(&mut mem, 1).is_err());
        assert_eq!(mem.peek32(stage_mgr + 0xE8) & 0xFF, 0xFF);

        // Non-chapter stage (e.g. Boss Rush bit 9 or Practice bit 1) must reject.
        set_cur(&mut mem, 0, 1, -1, 0, 1 << 9);
        assert!(debug_step_chapter_segment(&mut mem, -1).is_err());
        assert_eq!(mem.peek32(stage_mgr + 0xE8) & 0xFF, 0xFF);
    }

    #[test]
    fn guest_flow_kind_prevents_mid_battle_largetop_and_exits_cleanly_to_menus() {
        use zakuro_core::memory::{MemoryState, Permission};
        let mut ui = KiuUiState::new();
        let flags = Flags::default();
        let mut mem = Memory::new(false, 64 * 1024 * 1024);
        // Map mock code/rodata vtable pages (0x00A3_0000, 0x00CF_0000), BSS (0x00D6_0000), and heap (0x0800_0000).
        mem.map(0x00A3_0000, 0x2000_0000, 0x0001_0000, Permission::RW, MemoryState::Private);
        mem.map(0x00CF_0000, 0x2001_0000, 0x0001_0000, Permission::RW, MemoryState::Private);
        mem.map(0x00D6_0000, 0x2002_0000, 0x0001_0000, Permission::RW, MemoryState::Private);
        mem.map(0x0800_0000, 0x2003_0000, 0x0001_0000, Permission::RW, MemoryState::Private);

        let fn_noop: u32 = 0x00A3_A110;
        let fn_work: u32 = 0x00A3_A250;
        mem.write_bytes(fn_noop, &0xE12F_FF1Eu32.to_le_bytes()); // bx lr
        mem.write_bytes(fn_work, &0xE590_1000u32.to_le_bytes()); // ldr r1, [r0]

        let vt_stage: u32 = 0x00CF_C598;
        mem.write_bytes(vt_stage + 0x10, &fn_work.to_le_bytes());
        mem.write_bytes(vt_stage + 0x18, &fn_noop.to_le_bytes());

        let vt_menu: u32 = 0x00CF_C5C0;
        mem.write_bytes(vt_menu + 0x10, &fn_noop.to_le_bytes());
        mem.write_bytes(vt_menu + 0x18, &fn_work.to_le_bytes());

        let scene_mgr: u32 = 0x0800_1000;
        let stage_flow: u32 = 0x0800_2000;
        let menu_flow: u32 = 0x0800_3000;
        mem.write_bytes(KIU_SCENE_MGR_GLOBAL, &scene_mgr.to_le_bytes());
        mem.write_bytes(stage_flow, &vt_stage.to_le_bytes());
        mem.write_bytes(menu_flow, &vt_menu.to_le_bytes());

        let set_flow = |m: &mut Memory, ptr: u32| {
            m.write_bytes(scene_mgr + KIU_SCENE_MGR_FLOW_OFFSET, &ptr.to_le_bytes());
        };

        // 1. Entering StageFlow switches straight to TopOnly even before `said != 0`.
        set_flow(&mut mem, stage_flow);
        assert_eq!(read_guest_flow_kind(&mut mem), Some(GuestFlowKind::Stage));
        flags.bottom_blank.store(false, Ordering::Relaxed);
        let pre = ui.pre_frame(&flags, &mut mem, 0, false);
        assert!(pre.in_battle);
        assert!(!pre.bottom_shown);
        let post = ui.post_frame(&flags, &mut mem, pre, false, true);
        assert_eq!(post.layout, ScreenLayout::TopOnly);

        // 2. 240 consecutive frames of `said == 0` + `!big_portrait` + `on_frontend_menu = true`
        //    (Chaos Kin cutscene / Air 2 Dark Pit dive + 3DS battery icon) inside StageFlow:
        //    must NEVER pop into LargeTop!
        for frame in 0..240 {
            flags.on_frontend_menu.store(true, Ordering::Relaxed);
            let pre = ui.pre_frame(&flags, &mut mem, 0, false);
            assert!(pre.in_battle, "frame {frame} must stay in_battle inside StageFlow");
            assert!(!pre.bottom_shown, "frame {frame} must not reset bottom_shown");
            let post = ui.post_frame(&flags, &mut mem, pre, false, true);
            assert_eq!(post.layout, ScreenLayout::TopOnly, "frame {frame} must stay TopOnly");
        }

        // 3. Long Midstage Progress load (`active_flow == 0`, 240 frames) between segments
        //    holds TopOnly and NEVER pops into LargeTop!
        set_flow(&mut mem, 0);
        assert_eq!(read_guest_flow_kind(&mut mem), Some(GuestFlowKind::Transition));
        for frame in 0..240 {
            flags.on_frontend_menu.store(true, Ordering::Relaxed);
            let pre = ui.pre_frame(&flags, &mut mem, 0, false);
            assert!(pre.in_battle, "midstage load frame {frame} must hold in_battle");
            let post = ui.post_frame(&flags, &mut mem, pre, false, true);
            assert_eq!(post.layout, ScreenLayout::TopOnly, "midstage load frame {frame} must stay TopOnly");
        }

        // 4. Manual F2 toggle during StageFlow still works cleanly.
        set_flow(&mut mem, stage_flow);
        let pre_f2_on = ui.pre_frame(&flags, &mut mem, 1, true);
        let post_f2_on = ui.post_frame(&flags, &mut mem, pre_f2_on, false, true);
        assert_eq!(post_f2_on.layout, ScreenLayout::LargeTop);
        let pre_f2_off = ui.pre_frame(&flags, &mut mem, 1, true);
        let post_f2_off = ui.post_frame(&flags, &mut mem, pre_f2_off, false, true);
        assert_eq!(post_f2_off.layout, ScreenLayout::TopOnly);

        // 5. Exiting StageFlow to MenuFlow (Continue? Game Over / Results / SoloHub)
        //    immediately clears `in_battle` on Frame 0 (no 90-frame stall!).
        set_flow(&mut mem, menu_flow);
        assert_eq!(read_guest_flow_kind(&mut mem), Some(GuestFlowKind::Menu));
        flags.on_frontend_menu.store(true, Ordering::Relaxed);
        let pre_go = ui.pre_frame(&flags, &mut mem, 0, false);
        assert!(!pre_go.in_battle, "MenuFlow must clear in_battle immediately");
        assert!(pre_go.bottom_shown, "MenuFlow must re-enable bottom screen");
        let mut last_layout = ScreenLayout::TopOnly;
        for _ in 0..8 {
            let p = ui.pre_frame(&flags, &mut mem, 0, false);
            last_layout = ui.post_frame(&flags, &mut mem, p, false, true).layout;
        }
        assert_eq!(last_layout, ScreenLayout::UnifiedMenu);
    }

    #[test]
    fn menu_to_stage_transition_holds_top_only_instead_of_flashing_largetop() {
        use zakuro_core::memory::{MemoryState, Permission};
        let mut ui = KiuUiState::new();
        let flags = Flags::default();
        let mut mem = Memory::new(false, 64 * 1024 * 1024);
        mem.map(0x00A3_0000, 0x2000_0000, 0x0001_0000, Permission::RW, MemoryState::Private);
        mem.map(0x00CF_0000, 0x2001_0000, 0x0001_0000, Permission::RW, MemoryState::Private);
        mem.map(0x00D6_0000, 0x2002_0000, 0x0001_0000, Permission::RW, MemoryState::Private);
        mem.map(0x0800_0000, 0x2003_0000, 0x0001_0000, Permission::RW, MemoryState::Private);

        let fn_noop: u32 = 0x00A3_A110;
        let fn_work: u32 = 0x00A3_A250;
        mem.write_bytes(fn_noop, &0xE12F_FF1Eu32.to_le_bytes());
        mem.write_bytes(fn_work, &0xE590_1000u32.to_le_bytes());

        let vt_menu: u32 = 0x00CF_C5C0;
        mem.write_bytes(vt_menu + 0x10, &fn_noop.to_le_bytes());
        mem.write_bytes(vt_menu + 0x18, &fn_work.to_le_bytes());

        let scene_mgr: u32 = 0x0800_1000;
        let menu_flow: u32 = 0x0800_3000;
        mem.write_bytes(KIU_SCENE_MGR_GLOBAL, &scene_mgr.to_le_bytes());
        mem.write_bytes(menu_flow, &vt_menu.to_le_bytes());

        // 1. Start on Fiend's Cauldron inside MenuFlow.
        mem.write_bytes(scene_mgr + KIU_SCENE_MGR_FLOW_OFFSET, &menu_flow.to_le_bytes());
        flags.on_cauldron.store(true, Ordering::Relaxed);
        flags.bottom_blank.store(false, Ordering::Relaxed);
        let pre = ui.pre_frame(&flags, &mut mem, 0, false);
        let post = ui.post_frame(&flags, &mut mem, pre, false, true);
        assert_eq!(post.layout, ScreenLayout::FiendsCauldron);

        // 2. Player hits Move Out!: SceneManager clears active_flow to 0 (`Transition`)
        //    and cauldron unloads for ~22-30 frames before StageFlow mounts.
        //    Must hold `TopOnly` across the whole transition (never flash `LargeTop`)!
        mem.write_bytes(scene_mgr + KIU_SCENE_MGR_FLOW_OFFSET, &0u32.to_le_bytes());
        flags.on_cauldron.store(false, Ordering::Relaxed);
        for frame in 0..30 {
            let pre = ui.pre_frame(&flags, &mut mem, 0, false);
            let post = ui.post_frame(&flags, &mut mem, pre, false, true);
            assert_eq!(
                post.layout,
                ScreenLayout::TopOnly,
                "transition frame {frame} must stay TopOnly instead of flashing LargeTop"
            );
        }

        // 3. When a genuine un-merged MenuFlow screen mounts (e.g. Vault/Options),
        //    8 frames of debounce open modern 16:9 `UnifiedMenu` cleanly.
        mem.write_bytes(scene_mgr + KIU_SCENE_MGR_FLOW_OFFSET, &menu_flow.to_le_bytes());
        let mut last = ScreenLayout::TopOnly;
        for _ in 0..8 {
            let pre = ui.pre_frame(&flags, &mut mem, 0, false);
            last = ui.post_frame(&flags, &mut mem, pre, false, true).layout;
        }
        assert_eq!(last, ScreenLayout::UnifiedMenu);
    }

    #[test]
    fn unified_menu_touch_mapping_and_mode_toggles_are_exact() {
        // 1280x720 = 3.0x scale of 426.66666 x 240.
        // Split Stage bottom card: x = 245.66666..421.66666, y = 54..186 -> px x = 737..1265, y = 162..558
        assert_eq!(
            touch_on_unified(1280, 720, TOP_WIDTH, false, UNIFIED_SUB_SPLIT, 300.0, 360.0),
            None,
            "clicking left Top Showcase pane must not trigger bottom-screen touch"
        );
        let split_center = touch_on_unified(
            1280,
            720,
            TOP_WIDTH,
            false,
            UNIFIED_SUB_SPLIT,
            (UNIFIED_SPLIT_BOT_X + UNIFIED_SPLIT_BOT_W * 0.5) * 3.0,
            (UNIFIED_SPLIT_BOT_Y + UNIFIED_SPLIT_BOT_H * 0.5) * 3.0,
        )
        .expect("center of Split bottom card must map cleanly");
        assert!((split_center.0 as i32 - 160).abs() <= 1);
        assert!((split_center.1 as i32 - 120).abs() <= 1);

        // Active drag clamping past card edges keeps sliders/scrollbars smooth.
        assert_eq!(
            touch_on_unified_clamped(1280, 720, TOP_WIDTH, false, UNIFIED_SUB_SPLIT, 1279.0, 700.0),
            Some((319, 239))
        );
        assert_eq!(
            touch_on_unified_clamped(1280, 720, TOP_WIDTH, false, UNIFIED_SUB_SPLIT, 0.0, 0.0),
            Some((0, 0))
        );

        // Focus Overlay bottom card: x = 95.33333..331.33333, y = 22..199
        assert_eq!(
            touch_on_unified(1280, 720, TOP_WIDTH, false, UNIFIED_SUB_OVERLAY, 640.0, 650.0),
            None,
            "clicking description strip below Overlay card must not trigger bottom touch"
        );
        let overlay_center = touch_on_unified(
            1280,
            720,
            TOP_WIDTH,
            false,
            UNIFIED_SUB_OVERLAY,
            640.0,
            (UNIFIED_OVERLAY_BOT_Y + UNIFIED_OVERLAY_BOT_H * 0.5) * 3.0,
        )
        .expect("center of Overlay card must map cleanly");
        assert!((overlay_center.0 as i32 - 160).abs() <= 1);
        assert!((overlay_center.1 as i32 - 120).abs() <= 1);

        // Peek Top mode suppresses all touch hits so hidden controls cannot be misclicked.
        assert_eq!(
            touch_on_unified(1280, 720, TOP_WIDTH, false, UNIFIED_SUB_PEEK_TOP, 640.0, 360.0),
            None
        );

        // Verify H (peek top) and V (Split <-> Overlay) state transitions on KiuUiState.
        let mut ui = KiuUiState::new();
        ui.layout = ScreenLayout::UnifiedMenu;
        assert_eq!(ui.effective_unified_sub(), UNIFIED_SUB_SPLIT);
        assert!(ui.toggle_unified_mode());
        assert_eq!(ui.effective_unified_sub(), UNIFIED_SUB_OVERLAY);
        assert!(ui.toggle_pause_bottom());
        assert_eq!(ui.effective_unified_sub(), UNIFIED_SUB_PEEK_TOP);
        // Pressing V while hidden cleanly restores the active view without flipping unexpectedly.
        assert!(ui.toggle_unified_mode());
        assert_eq!(ui.effective_unified_sub(), UNIFIED_SUB_OVERLAY);
    }

    #[test]
    fn solo_boss_battle_stage_flow_ignores_stale_together_menu_ids() {
        use zakuro_core::memory::{MemoryState, Permission};
        let mut mem = Memory::new(false, 64 * 1024 * 1024);
        mem.map(0x00A3_0000, 0x2000_0000, 0x0001_0000, Permission::RW, MemoryState::Private);
        mem.map(0x00CF_0000, 0x2001_0000, 0x0001_0000, Permission::RW, MemoryState::Private);
        mem.map(0x00D6_0000, 0x2002_0000, 0x0001_0000, Permission::RW, MemoryState::Private);
        mem.map(0x00E6_0000, 0x2003_0000, 0x0001_0000, Permission::RW, MemoryState::Private);
        mem.map(0x00EE_0000, 0x2004_0000, 0x0001_0000, Permission::RW, MemoryState::Private);
        mem.map(0x0800_0000, 0x2005_0000, 0x0001_0000, Permission::RW, MemoryState::Private);

        let fn_noop: u32 = 0x00A3_A110;
        let fn_work: u32 = 0x00A3_A250;
        mem.write_bytes(fn_noop, &0xE12F_FF1Eu32.to_le_bytes());
        mem.write_bytes(fn_work, &0xE590_1000u32.to_le_bytes());
        let vt_stage: u32 = 0x00CF_C598;
        mem.write_bytes(vt_stage + 0x10, &fn_work.to_le_bytes());
        mem.write_bytes(vt_stage + 0x18, &fn_noop.to_le_bytes());
        let vt_menu: u32 = 0x00CF_C5C0;
        mem.write_bytes(vt_menu + 0x10, &fn_noop.to_le_bytes());
        mem.write_bytes(vt_menu + 0x18, &fn_work.to_le_bytes());

        let scene_mgr: u32 = 0x0800_1000;
        let stage_flow: u32 = 0x0800_2000;
        let menu_flow: u32 = 0x0800_3000;
        mem.write_bytes(KIU_SCENE_MGR_GLOBAL, &scene_mgr.to_le_bytes());
        mem.write_bytes(stage_flow, &vt_stage.to_le_bytes());
        mem.write_bytes(menu_flow, &vt_menu.to_le_bytes());

        // Populate stale `.bss` menu tag `_m/dl` + `menu_id = 43` (Gear Sets) as left behind
        // when entering Solo Boss Battles (`BossBattleStage`) with `OnlineManager` inactive.
        mem.write_bytes(0x00E6_CEB4, &((b'_' as u32) << 24).to_le_bytes());
        mem.write_bytes(0x00E6_CEB8, b"m/dl");
        mem.write_bytes(0x00E6_CECC, &43u32.to_le_bytes());
        mem.write_bytes(scene_mgr + KIU_SCENE_MGR_FLOW_OFFSET, &stage_flow.to_le_bytes());

        assert_eq!(read_guest_flow_kind(&mut mem), Some(GuestFlowKind::Stage));
        assert!(!is_online_manager_active(&mut mem));
        assert_eq!(
            read_guest_together_state(&mut mem),
            None,
            "Solo Boss Battles must not fall through to stale Together menu IDs"
        );

        // Transition (`active_flow == 0`) with `OnlineManager` inactive must also ignore stale `.bss` IDs.
        mem.write_bytes(scene_mgr + KIU_SCENE_MGR_FLOW_OFFSET, &0u32.to_le_bytes());
        assert_eq!(read_guest_flow_kind(&mut mem), Some(GuestFlowKind::Transition));
        assert_eq!(
            read_guest_together_state(&mut mem),
            None,
            "Solo stage transitions must not flash Together on stale .bss IDs"
        );

        // Genuine Together menu inside `MenuFlow` still detects `TOGETHER_SUB_GEAR_SETS`.
        mem.write_bytes(scene_mgr + KIU_SCENE_MGR_FLOW_OFFSET, &menu_flow.to_le_bytes());
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_GEAR_SETS));

        // Genuine Together 3D match inside `StageFlow` with `OnlineManager` active still detects `TOGETHER_SUB_MATCH_HUD`.
        mem.write_bytes(scene_mgr + KIU_SCENE_MGR_FLOW_OFFSET, &stage_flow.to_le_bytes());
        let online_mgr: u32 = 0x0800_4000;
        mem.write_bytes(KIU_ONLINE_MGR_GLOBAL, &online_mgr.to_le_bytes());
        mem.write_bytes(online_mgr + KIU_ONLINE_MGR_INIT_OFFSET, &1u32.to_le_bytes());
        mem.write_bytes(0x00EE_30A8, &0x101u32.to_le_bytes());
        mem.write_bytes(0x00EE_3288, &1u32.to_le_bytes());
        assert_eq!(read_guest_together_state(&mut mem), Some(TOGETHER_SUB_MATCH_HUD));
    }
}

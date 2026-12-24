# Changelog

All notable changes to **Kid Icarus: Uprising Recompiled** *(formerly **UprisingNX**)* are documented in this file.

## [0.4.3] - 2026-12-22 — Tirelessness

### Added
- **Play Coins Awarded on Chapter Clear (PC + Android):**
  - Clearing a Solo chapter now awards **Play Coins** equal to the chapter's intensity rounded up (`+0` to `+10` per clear, capped at the 3DS maximum of `300`) and persists them directly to `gamecoin.dat`, letting you earn coins naturally for the **Idol Toss** egg machine.
- **Keep Display Awake on Controller Input (PC, co-authored with @allie-hawthorne):**
  - Prevents the OS display sleep timer / screensaver from triggering while the window is focused and a gamepad has been active within the last 10 minutes across Windows (`SetThreadExecutionState`), macOS (`NSProcessInfo` `NSActivityIdleDisplaySleepDisabled`), and Linux (D-Bus `ScreenSaver` / `PowerManagement.Inhibit`), releasing immediately on focus loss or idle timeout.
- **Startup Audio Diagnostics (PC + Android):**
  - Logs the opened host audio sample rate, mute state, and master/voice volume levels at startup (or `--mute` CLI override) to make troubleshooting silent launches immediate.

### Changed
- **Smarter First-Launch Frame Rate & Interpolation Defaults (PC + Android):**
  - Enabled **Frame Interpolation** by default on desktop platforms (remains off by default on Android).
  - Enabled **Native 60 FPS** by default on first launch for **NVIDIA GPUs** (all platforms) and **macOS**, while keeping it opt-in on other GPUs.
- **Disabled `F9` / `F10` Layout Hotkeys in Release Builds (PC):**
  - Disabled the debug `F9` / `F10` screen-layout toggle hotkeys (and hid their UI hints) in release builds so players cannot accidentally switch screen layouts mid-game.
- **RecompLauncher Discord Status & Documentation (#100, thanks @Xarishark):**
  - Marked `"handles_discord_presence": true` in `recomplauncher.json` so launchers defer Discord Rich Presence directly to the game, and updated README architecture/multiplayer diagrams and Japanese ROM documentation.

### Performance
- **macOS MoltenVK Shader Compilation Hitch Fix (macOS):**
  - Disabled synchronous `FAIL_ON_PIPELINE_COMPILE_REQUIRED` pipeline cache lookups on MoltenVK (which still compiled Metal PSOs synchronously on the draw thread for 35–95 ms per lighting specialization instead of using the background compiler pool), added a slow-hit circuit breaker for non-library Vulkan drivers, and capped macOS background compiler threads (`2–3`) to avoid saturating Apple Silicon P-cores during CPU vertex shading.
- **Android Game Mode, ADPF & Per-Frame GPU Overhead Reduction (Android + PC):**
  - Integrated Android **Game Mode** and **ADPF** (Performance Hint Manager), tuned low-tier mobile defaults, and removed redundant per-frame `GpuCell` barriers.

### Fixed
- **Chapter 18 Magnus Camera & Z-Targeting (#97) and Chapter 25 Great Sacred Treasure / Hades Fixes (#99, PC + Android + NX):**
  - Fixed Chapter 18 (Magnus) camera aiming and Z-targeting lock-on regressions (#97).
  - Fixed Chapter 25 Great Sacred Treasure **Manual Barrel Roll** not triggering reliably (#99), and fixed Chapter 25 **Continue** Hades boss spawns when running at Native 60 FPS.
- **Intel Arc (Xe2) Vulkan `VK_ERROR_DEVICE_LOST` Crash & GPU Compatibility (PC + Android):**
  - Flattened the runtime FMV upscaler fragment shader (`present_fmv.frag`) to eliminate nested `inout` function-call spills that caused `VK_ERROR_DEVICE_LOST` during intro/FMV playback on Intel Arc (Xe2 / B-series) GPUs, and added a `ZAKURO_FMV_UPSCALE=0` override.
  - Gated `VK_IMAGE_USAGE_SAMPLED_BIT` on depth surfaces behind `VK_FORMAT_FEATURE_SAMPLED_IMAGE_BIT` checks and added a portable Vulkan `depthClamp` fallback for drivers without hardware depth clamping.
  - Scoped Windows default async Vulkan presentation (`zakuro-present`) to NVIDIA GPUs (opt-in via `ZAKURO_ASYNC_PRESENT=1` on AMD/Intel).
- **First-Launch Hardware Auto-Defaults Preserved on Fresh Installs (PC + Android):**
  - Fixed fresh `--data` / RecompLauncher / Quiver / Android launches clobbering GPU-tuned defaults (`resolution`, `anisotropy`, `scale`, `native_60fps`, `frame_interpolation`) when initial `console_id` generation saved `settings.toml` before hardware detection ran.
- **Frontend Menu GPU Sync & Manual/Dual-Screen Hub Layouts (PC + Android + NX):**
  - Restored Frame-N frontend menu GPU sync to eliminate single-frame glitches in frontend menus.
  - Set `menu_override` properly for manual and dual-screen layouts so merged single-screen hub warps are bypassed cleanly.

## [0.4.2] - 2026-12-17 — Lightweight

### Added
- **Native 60 FPS Simulation & 60→N High-Refresh Interpolation (PC + Android + NX):**
  - Added a toggleable **Native 60 FPS** mode (off by default; ported from Darkshade's v406 engine research and patch, credited in the README) that runs *Kid Icarus: Uprising*'s simulation natively at **60 Hz** (`1/60 s` step) with half the input latency of 30 FPS — while seamlessly combining with Zakuro's GPU frame interpolation for **90 / 120 / 144 / 165 / 240 FPS / Uncapped** displays (`60→N` replay).
  - Includes atomic dynamic **30 ↔ 60 FPS** scheduler queue conservation (including seamless cross-rate save-state loading, and automatically dropping to 30 FPS during foreground Moflex movies and Together Mode online matches so multiplayer peers stay 100% in sync), real-time stage-entry 60 FPS, one-way platform lip correction, script fade completion, 3D projectile/listener Doppler audio compensation, paired 30 Hz passive/ground item & Daybreak collision cadence, weapon reload/fire-interval quantization, enemy firing cadence/overshoot handling, and item lifetime/timeout parity fixes.
  - Added an experimental **Native 60 fps** toggle with automatic 30 FPS fallback on **Nintendo Switch**.
- **Android Dual-Screen Support, `.zip` Save Backups & Signed Release APKs (Android):**
  - Added an Android **Display mode** setting (**Single Screen** vs. **Dual Screen**, auto-defaulting to **Dual Screen** on dual-screen handhelds/foldables) that renders the live 3DS bottom screen — including battle portraits, powers, and menus — on the secondary display with hotplug and lifecycle support.
  - Added native **`.zip` save backup export** and **multi-file / multi-`.zip` / mixed-folder save import** in Settings so players on Android 11+ (including Galaxy S25 and other scoped-storage devices) can back up and restore saves directly in-app.
  - Signed Android APKs with a persistent release keystore and monotonic `versionCode`, and attached Android APKs directly to GitHub Releases for seamless in-place updates without losing saves.
- **Japanese ROM Support (`CTR-P-AKDJ` / `0004000000030000`, PC + Android + NX):**
  - Added support for decrypted Japanese *Shin Hikari Shinwa: Palutena no Kagami* ROMs alongside USA and European dumps, including updated ROM setup prompts and documentation.
- **ROM-Extracted KIU Menu Sound Effects & Cascading Tab Animations (PC + Android):**
  - Extracts authentic *Kid Icarus: Uprising* UI click, confirm chime, back/cancel, and slider tick sounds directly from the user's loaded ROM (`resident/02.snd`) synchronously at boot (~0.4 ms, zero copyrighted audio shipped; silently no-ops if unavailable) and plays them cleanly even while paused in the Escape and Settings menus, with a **Menu sound effects** toggle under **Settings → Audio & Window**.
  - Replaced horizontal tab sliding in **Settings** and **Multiplayer** with a crisp bottom-up cascading fly-in where individual rows and cards glide into place one by one without scrollbar jitter.
- **Runtime FMV Upscaler (PC + Android):**
  - Added a runtime edge-directed upscaler for pre-rendered Moflex FMV cutscenes (including the intro movie), automatically scaled to match your **Internal resolution** setting.
- **HUD Designer Upgrades & Controller / UI Preset Sharing (PC + Android):**
  - Made the on-foot **Power Name** label independently movable, scalable, and tintable inside the visual **HUD Layout Designer**.
  - Added customizable RGB text colors for **dialogue subtitles** and **power names**.
  - Added **Import / Export Preset (`.toml`)** buttons to back up or share your Controller bindings and HUD/UI settings.
- **Expanded Controls: Dedicated Tap Dodge, Camera Zoom Bindings, Walk-by-Default & Global Gyro Aiming (#89, PC + Android):**
  - Added **Dedicated Tap Dodge (Land)** for instant 1-button directional dash-dodges (even while walking or already sprinting) or quick backsteps from idle, keeping **Manual Barrel Roll** as the dedicated Air Battle roll action.
  - Added optional Ground-only controller bindings for **Camera Zoom In**, **Camera Zoom Out**, and **Cycle Camera Zoom** (`100% → 135% → 170%`, unbound by default) under **Settings → Controller → Ground**.
  - Added a **Walk by default** keyboard movement option and a **Local vs. Global (World / Gravity)** gyro aiming space selector under **Settings → Controller**.
  - Added parchment hover / `X` hint cards to custom control bindings, and dimmed inactive **Barrel Roll** / **Sprint / Dodge** bindings with hover warnings when their parent toggles above are disabled.
- **Single-Screen 16:9 Convert to Hearts & File Select Delete UI (PC + Android + NX):**
  - Rebuilt **Convert to Hearts** for single-screen 16:9 play with centered confirmation modals over a dark scrim while keeping the 3D grinding animation unobstructed.
  - Added a trash-icon delete button (and `Delete` key shortcut) directly to the 16:9 **File Select** screen with cleanly composited, centered confirmation modals.

### Changed
- **Update Notice Visibility, OpenGL (Software) Warning & Android Controls Cleanup (PC + Android + NX):**
  - Kept the **Update Available** notice visible longer and persisted the title-screen update badge.
  - Labeled the legacy fallback renderer as **OpenGL (Software)** with a clear performance warning in both Settings and the backend confirmation popup.
  - Hid the keyboard controls helper panel on Android and renamed the desktop toggle to **Show keyboard controls panel** for clarity.

### Performance
- **Android Vulkan Performance Overhaul (Android):**
  - Enabled the dedicated `zakuro-present` async present thread on Android (with landscape `VK_SUBOPTIMAL_KHR` handling and clean background suspend/resume).
  - Eliminated periodic `1f080000+5dc00` GPU→CPU memory sync write-back stalls during gameplay and bypassed 12–18 ms stock-Adreno pipeline cache-miss stalls with a miss circuit breaker and `2–4` lowered-priority background compiler threads.
  - Enabled multi-threaded `shade_ahead` CPU vertex shading by default on stock Android GPUs, enabled GPU vertex shading on Turnip/dynamic-state drivers, and added a Vulkan compute depth-downscale shader (`depth_downscale.comp`) replacing CPU depth readback scaling.
  - Stripped release symbols and pruned unused dependency `.so` libraries on Android to shrink APK size.
- **Async Vulkan Present Thread on Windows & macOS + Lower RAM Footprint (PC + Android + NX):**
  - Enabled the dedicated `zakuro-present` thread by default on **macOS** and **non-AMD Windows** GPUs for significantly higher uncapped/interpolated frame rates, and fixed a `MAP_JIT` `EFAULT` when reloading AOT caches on Apple Silicon macOS.
  - Lazy-grew Vulkan staging rings and reclaimed `SharedMemory` FCRAM to cut baseline host RAM usage.

### Fixed
- **Air Barrel Roll & Land Tap Dodge Reliability (PC + Android):**
  - Fixed Air **Manual Barrel Roll** dropping presses during rapid-fire and charge-shot states (`StAirShootRapid` / `StAirShootRapidStart` / `StAirShootCharge`), fixed fast `Shift` / Tap Dodge taps completing between frames via rising-edge latches, and seeded velocity on neutral-stick and screen-edge presses so barrel rolls fire consistently even while firing.
  - Fixed Land **Tap Dodge** staying active across both 60 Hz HID sub-samples in a tick, cleanly interrupting continuous sprint (`StDash`) into a fresh directional dodge burst, and properly suppressing shared controller/keyboard bindings across `gilrs` controllers, Land camera zoom, `R3` bottom-screen toggle, `Shift` walk, scroll wheel, and Air ↔ Land swaps.
- **Menu Hover & Gyro Pointer Auto-Confirm (#87, PC):**
  - Fixed hovering an already-focused save book on File Select or waking the Gyro Pointer on a menu from immediately auto-confirming `A`, and added edge-arming across pointer wake and layout transitions.
- **Desktop Overlay Hotkey Collisions & Android Soft Keyboard Input (PC + Android):**
  - Guarded unmodified single-key app shortcuts (`F1`, `F2`, `F9`, `F10`, `F11`, `Tab`, `Esc`, etc.) when OS/overlay modifier combos (such as NVIDIA App / ShadowPlay `Alt+F1`/`Alt+F2`/`Alt+F9`/`Alt+F10` or `Alt+Tab`) are held so recording shortcuts no longer pop up the bottom screen.
  - Fixed Android soft keyboards (Gboard, SwypeType, SwiftKey) failing to appear, re-open after dismissal, reset cleanly when switching between text fields, or commit text in the **Cheats** menu and other `TextEdit` fields.
- **Vanilla KIU Engine Crash & Leak Guards (PC + Android + NX):**
  - Ported five vanilla stability guards from Darkshade's v406 research (active at both 30 and 60 FPS): null-actor component lookup guard, post-match idol award readiness & intrusive-list null-owner guards, full resource arena guard, and failed resource pool-init leak fix.
- **Menu Transition Flashes, Mid-Battle 2-Screen Pop-Ins & Replay Clipping (PC + Android + NX):**
  - Eliminated brief dual-screen unload flashes when transitioning between **Move Out!**, **Chapter Select**, **Fiend's Cauldron**, and launching chapters.
  - Switched mid-battle layout detection to ground-truth `StageFlow`/`MenuFlow` state, stopping random 2-screen pop-ins during battles (such as the Chaos Vortex / Chaos Kin fight), fixed Solo Boss Battles (`BossBattleStage`) and scene transitions being misclassified as Together Mode due to stale menu IDs (which overlaid the bottom screen mid-fight and dropped Native 60 FPS back to 30 FPS), and isolated File Select modal clicks from hidden save slots behind the scrim.
  - Clipped CPU-shaded placed vertices after clip-space interpolation in replay mode to prevent off-screen stretch artifacts on integrated GPUs.
- **Sky Jump / Jump-Pad Camera Lock (#83, PC + Android + NX):**
  - Released jump-pad / Sky Jump mode 8 camera control cleanly as soon as the player steers.
- **Windows Fullscreen Framing & Windowed Size Restore (PC):**
  - Fixed entering Fullscreen from a maximized/windowed window leaving black borders around a smaller viewport on Windows, and fixed exiting Fullscreen back to Windowed so the previous (and newly moved) window size and position are reliably restored across async resize bounces.
- **Pre-7.x Slot 0x2C Encrypted ROM Detection (PC + Android):**
  - Properly detected pre-7.x Slot `0x2C` (`crypto_method == 0x00`) encrypted dumps and updated the notice to clearly state that the ROM is encrypted and a decrypted dump is required.

## [0.4.1] - 2026-12-11 — Autoreticle

### Added
- **Separate Ground & Flight Bindings, Vehicle Actions & Bindable Center Camera (#79, PC + Android):**
  - Split **Keyboard & Mouse** and **Controller** bindings into independent **Ground** and **Flight** layouts with a shared **Ground / Flight** selector that also scopes aim speed and inversion settings cleanly per mode. Existing configs migrate automatically without changing how anything plays.
  - Added dedicated **Exit Vehicle** and **Vehicle Special (Dash / Jump / Shield)** bindings for Exo Tank, Cherubot, and Aether Ring sections (`F` / `Left Shift` on keyboard, `B` / `A` on controller by default).
  - Made controller **Center Camera** freely rebindable (defaults to `L3`, with clear conflict notices if shared with Sprint / Dodge, Free Camera Pan, or Fire).
- **Gyro Pointer in Game Menus (PC):**
  - Added an opt-in **Gyro pointer in menus** toggle under **Settings → Controller** so motion-capable controllers can point directly at KIU's native menus like a mouse, press/drag with `ZR`, and recenter with `Recenter Reticle (Y)` while keeping D-pad and stick navigation intact.
- **Parchment UI & HUD Customization Polish (#74, #75, #76, #77, #78, PC + Android):**
  - **Controller-Friendly Setting Tooltips (#74):** Replaced hover-only descriptions with parchment `(?)` hint buttons that open cleanly on controller focus or click and dismiss automatically as focus moves.
  - **Remembered Custom HUD (#75):** Switching between built-in HUD presets (`Default`, `Compact`, `Minimal`, etc.) now preserves your saved **Custom** HUD layout and prompts before overwriting it when you edit a built-in preset.
  - **Per-Category HUD Opacity (#76):** Added independent opacity sliders for **Orbs**, **Hearts**, **Buffs**, and **Pickups** in the HUD Layout Designer.
  - **Pause Menu Icons (#77):** Added custom vector parchment icons to Pause menu action buttons.
  - **Custom UI Font Picker (#78):** Added a **UI Font** selector under **Settings → System** and updated system font discovery to skip fonts lacking Latin/Japanese coverage.
- **Safe Graphics Backend Fallback & Confirmation Trial (PC):**
  - Automatically falls back to the alternate graphics backend (**Vulkan ↔ OpenGL**) if the chosen backend fails to initialize on launch, and guards manual backend switches with a **Keep / Revert** confirmation modal that auto-reverts if a new backend fails or crashes.
- **ROM Integrity Verification & In-App Texture Dumping (PC + Android):**
  - Added **Verify ROM** in **Settings → System** to validate ROM checksums in the background and identify known official USA / EUR releases vs. modified/corrupted dumps.
  - Added an in-app **Dump Textures** toggle and **Open Texture Dump Folder** shortcut in **Settings → Mods**, plus nested `pack.json` scope support for organized HD texture packs.
- **Linux Window System Selector & Steam Wayland Support (#80, Linux):**
  - Added a **Window system** setting (`Automatic`, `X11 (XWayland)`, `Wayland`) under **Settings → Audio & Window** (overridable via `ZAKURO_X11=1/0`). In `Automatic` mode, launching under Steam in a Wayland session automatically selects **X11 (XWayland)** so the Steam Overlay and Steam Input controller configs attach properly, and falls back to native HID gyro whenever SDL only sees gyro-less Steam Input virtual gamepads.

### Performance
- **Dedicated Vulkan Present Thread & Cached CPU Screen Reads (PC + Android):**
  - Cached CPU-side bottom-screen reads per emulated frame (invalidated on frame advance and state load) and skipped redundant Vulkan screen texture uploads when pixel buffers haven't changed (with dropped-frame invalidation so paused screens never go stale).
  - Moved non-blocking Vulkan acquire/present (`MAILBOX` / `IMMEDIATE`) onto a dedicated `zakuro-present` thread with bounded 2-second drain/shutdown timeouts — cutting main-thread present overhead from ~1.4 ms down to ~0.22 ms per shown frame at 6× uncapped with frame interpolation. Enabled by default on **Linux + NVIDIA** and opt-in (`ZAKURO_ASYNC_PRESENT=1`, or `0` to force off) on Windows, macOS, and AMD/Intel GPUs.

### Fixed
- **Land Camera Auto-Turns Yielding to Player Steering (#81, PC + Android + NX):**
  - Yielded KIU's on-foot automatic camera turns (melee combos, reposition dashes, and finish-the-pan follow-throughs) whenever the player is actively steering the camera, preventing sudden snap-backs while aiming or turning.
- **Mouse Cursor Reappearing & Focus-Return Recapture (PC):**
  - Prevented `egui-winit` from re-showing the OS cursor behind the app's back when the pointer re-enters the window after `CursorLeft`, preserved recapture state across duplicate Wayland/compositor `Focused(false)` events, re-asserted deferred cursor grabs on pointer entry/click, debounced `absolute_pointer_aim` detection during window re-entry, and recaptured immediately on Resume/Esc for KBM players.
- **Controller Menu D-Pad Isolation (PC + Android):**
  - Kept the physical D-pad acting as the 3DS D-pad inside game menus even when in-battle Power buttons are rebound away from the D-pad.
- **v0.4.0 Menu & Gameplay Frame-Rate Dip Regression (#73, PC + Android):**
  - Tightened `coupled_60` non-blocking present spacing (`MAILBOX` / `FIFO_LATEST_READY`) to a `14 ms` floor applied only on interpolated odd-VBlank `real` frames (leaving menus and non-interpolated frames untouched), eliminating the 40–55 FPS menu/gameplay dips and audio crackles introduced in v0.4.0.
- **Mesa OpenGL Startup, OpenGL MSAA Overhead & DSP ADPCM Audio Fixes (PC + Android):**
  - Renamed a GLSL reserved word (`active` → `drag_active`) in the OpenGL 3.30 Core presenter shader that prevented OpenGL from starting on Mesa (AMD/Intel/Steam Deck), and updated the OpenGL pixel-format picker to prefer hardware-accelerated configs with the fewest MSAA samples instead of 16–32× resolve buffers.
  - Fixed DSP ADPCM audio glitches/truncation when KIU extends an active ADPCM buffer mid-playback.
  - Added anonymous relay telemetry to the Cloudflare lobby worker via Workers Analytics Engine.

## [0.4.0] - 2026-12-10 — Together At Last

### Added
- **Online & Local Multiplayer — Full Together Mode (PC + Android, Cross-Play & USA ↔ EUR):**
  - Play **Light vs. Dark** and **Free-for-All** online with up to 6 players across Windows, Linux / Steam Deck, macOS, and Android (including USA ↔ EUR cross-region matches) through a new parchment **Multiplayer** menu with Light vs. Dark Pit/Dark Pit backdrop, vector padlock icons, inline locked-room password prompts, and a live corner status badge (`Room · NP · Host / Ping · Direct / Relayed`).
  - **Invite / Friends:** Zero port-forwarding private rooms over encrypted **Iroh QUIC P2P** with read-only `Direct` vs. `Relayed (<region>)` connection diagnostics and host ping readout, plus a **Hide IP (Private Cloud Relay)** toggle that routes unlisted invite-code rooms through Cloudflare edge relays so neither hosts nor players ever see each other's IP address.
  - **Public Rooms:** Built-in **IP-protected Cloudflare edge public room browser** with dedicated **Browse & Join** and **Create Public Room** views, **11 selectable global regions** (`Auto (Nearest)`, `NA-West`, `NA-East`, `South America`, `EU-West`, `EU-East`, `Middle East`, `Africa`, `Asia-NE (JP/KR)`, `Asia-SE`, `Oceania`), selectable **Max Players** (`2–6`), optional room passwords, and an advanced **Custom Server...** drawer.
  - **LAN & Legacy Citra / Azahar Compatibility:** Automatic UDP **LAN** room discovery alongside legacy **Citra / Azahar (UDP ENet)** room support.
  - **Lobby & Fair-Play Features:** Persistent multiplayer **Nickname** (saved automatically and synced into Together mode in place of your save-file name), host **Kick / Ban** controls, automatic host promotion, continuous emulation while paused/in menus during online sessions, and automatic lockouts for Cheats, Save States, and Z-Target auto lock-on while connected to a room.
  - *(Note: **Pretendo Online** is currently disabled/coming later, and Nintendo Switch remains offline/local-only for now.)*
- **Full 16:9 Single-Screen Together Mode UI & Match HUD (PC + Android + NX):**
  - Rebuilt Together mode end-to-end for 16:9 single-screen play: Hub, Mode Select, Gear Select, Waiting Room / Practice Range (with **Players & Teams** quick access in the Pause menu), Live Matches (**Light vs. Dark** and **Free-for-All**), and Post-Match **Podium**, **Mystery Bonus**, and **Final Standings** screens.
  - Added **overhead player HP & weapon markers**, the **selected Power name** centered above the Light vs. Dark team bar, a **condensed picked-up item slot** beside the Powers tray, Mii silhouette fallbacks when no system Mii resource file is present, and a smooth **slide-off / slide-back team healthbar toggle** (rebindable — defaults to **`Tab`** on keyboard and **`D-Pad Up`** on controller, while keeping `F2` / `R3` as the classic dual-screen escape hatch).
- **9-Slot Save State Dropdown Selector (PC + Android):**
  - Replaced the sideways `DragValue` slot bar in the Pause menu with a full-width 9-slot (`1–9`) **Save State dropdown** showing each slot's saved timestamp or `Empty` status — fully navigable by controller — and automatically discards any legacy state files outside slots `1–9`.
- **Automatic Desktop / TV UI Scaling & Smooth Major Tab Animations (PC + Android):**
  - Automatically scales Pause, Settings, and Multiplayer menus with window size and TV / high-DPI displays so text and controls stay crisp and legible from couch distance.
  - Added smooth bidirectional horizontal slide-and-fade transitions when switching major tabs in both **Settings** and **Multiplayer** (with **L / R** bumper cycling in both).
- **Nintendo Switch 16:9 Widescreen Default (NX):**
  - Made **16:9 Widescreen** the default aspect ratio on Nintendo Switch (eliminating side black bars on 1280×720 displays) with a toggleable `16:9 Widescreen` / `5:3 (3DS)` Video option and updated touchscreen coordinates.

### Changed
- **Refined Default Mouse Aim & Sprint Behavior (PC):**
  - Updated default mouse aim to **Always On** with **Mouse Acceleration off**, and improved Walk/Run responsiveness so activating Sprint while already moving transitions cleanly without needing to stop first.
- **Save State Schema Revision & Parchment Notice Dialog (PC + Android):**
  - Tagged save states with schema revision `-r2` for the new multiplayer service state so incompatible states from older builds display a clear parchment **NOTICE** modal instead of raw binary decoder errors.

### Performance
- **Vulkan `FIFO_LATEST_READY` & Multiplayer Transport Tuning (PC + Android):**
  - Preferred `VK_KHR/EXT_present_mode_fifo_latest_ready` before queued `FIFO` for lower-latency tear-free presentation on supported drivers, and capped first-launch auto-resolution at `6×` (`1440p`).
  - Coalesced outbound P2P frame batches with buffered QUIC reads on a 4-worker Tokio runtime and omitted coarse Cloudflare `locationHint` on `Auto` region so public rooms spawn on the closest edge PoP.

### Fixed
- **Controller Menu Navigation, Dropdowns & Button Highlight Overhaul (#67, PC + Android):**
  - Switched vertical controller navigation outside popups from linear `Tab` walking to true **2D spatial row navigation** (`ArrowUp`/`ArrowDown` across rows, `ArrowLeft`/`ArrowRight` across horizontal siblings and sliders) with deterministic Tab Bar ↔ ScrollArea ↔ Back bridging — eliminating `Up`/`Down` jumping sideways across buttons, tabs, and slider number boxes.
  - Trapped controller focus strictly inside open `ComboBox` dropdown popups so pressing **Up** at the top or **Down** at the bottom never exits the dropdown, and pressing **Confirm (A)** selects the item, auto-closes the dropdown, and restores focus to the dropdown trigger.
  - Filled focused and hovered interiors of parchment buttons, `ComboBox`es, checkboxes, and dropdown items with warm Kid Icarus gold/parchment highlights rather than only changing outlines.
  - Made modal error/notice popups (`NOTICE`) cleanly dismissible via controller **A**, **B**, or **Esc** without leaking input to or closing menus underneath.
  - Fixed controller scrollbars in Settings, Changelog, Achievements, and Multiplayer so D-Pad / Left Stick smoothly scrolls all the way to the bottom past the last focusable item, and added smooth **Right-Stick** scrolling across all overlay menus.
- **60 FPS Frame Interpolation Pacing Under `MAILBOX` / `FIFO_LATEST_READY` on Steam Deck & 60 Hz Displays (PC):**
  - Raised `coupled_60`'s minimum non-blocking present spacing to a full `FRAME_TIME` (`~16.715 ms`), preventing fast odd-VBlank `real` presents from overtaking slightly-late even-VBlank `between` presents inside the same 60 Hz scanout window and causing periodic 30 ↔ 60 FPS bursts.
  - Added a multiplayer-only adaptive interpolation safety guard that temporarily pauses 60+ FPS interpolation if a weak or throttled GPU falls below 100% emulation speed during a match (single-player is unaffected), and tuned base Apple Silicon (M1–M4) first-launch defaults to `3×` internal resolution.
- **macOS LAN Discovery & AMD Windows OpenGL 3.3 Core Startup Fixes (PC):**
  - Added `NSLocalNetworkUsageDescription`, `SO_REUSEPORT`, per-interface `IP_MULTICAST_IF`, and directed subnet broadcasts so macOS Sequoia LAN hosting and browsing work reliably across multi-interface hosts.
  - Removed a GLSL 4.20 uniform initializer from the OpenGL 3.30 Core presenter shader that caused strict AMD Windows Adrenalin drivers to fail startup, and routed backend startup errors to `zakuro.log`.
- **Together Mode Stability, Tutorial Menu Lockout & Solo HUD Isolation (PC + Android + NX):**
  - Fixed an issue where watching the initial Together mode tutorial could leave `Esc` clicking through submenus or lock out the Escape/Settings menu until restart.
  - Scoped Together Waiting Room and Live Match HUD detection tightly so Solo Chapter 1 and the Practice Area are never misdetected, fixed blue HUD background artifacts when items/powers activate in matches, fixed loading-tip and angel-name alignment quirks, and fixed a prefetch-abort crash in `MiiMgr::CanEnqueue` / Together nickname sync.
  - Fixed Multiplayer modal z-ordering so `Region` and `Max Players` dropdowns render cleanly above the modal, and fixed post-match UDS teardown hangs.
- **Multiplayer Security Audit Fixes & RecompLauncher Pipe Reconnect (PC + Android):**
  - Applied security hardening across the Cloudflare lobby worker, P2P, TCP, UDS, Download Play, and cheat-lockout layers.
  - Dropped unused achievement events and added automatic Windows named-pipe reconnect retries for RecompLauncher syncing.

## [0.3.9] - 2026-12-06 — Treasure Hunt

### Added
- **Unified Achievements System & RecompLauncher Integration (PC + Android):**
  - Added a built-in parchment **Achievements** browser in **Settings** (`Story`, `High Scores`, `Intensity`, `Feats`) with custom pastel duotone portrait badges, progress bars, smooth top-right slide-in unlock toasts (with a **Test Popup** preview button), and live chapter-completion / score / intensity unlocks — including replaying chapters on already-completed saves.
  - Keeps achievements past Chapter 9 hidden until you reach them.
  - Full **RecompLauncher** (`RL_SESSION`) integration with automatic JSON progress syncing (`achievements.json`) and an **Achievement Popups** preference (`Auto`, `Always`, `Off`).
- **Dynamic In-Game Button Prompts (PC + Android + NX):**
  - Automatically replaces 3DS button glyphs inside dialogue, tutorials, and menus with matching **PlayStation**, **Xbox**, **Nintendo**, or **Keyboard & Mouse** prompts based on your active input device (configurable under **Settings → Controls**).
- **Voice Lines Volume Slider (PC + Android):**
  - Added a dedicated **Voice Lines Volume** slider (`0%–200%`) in **Settings → Audio & Window** so you can boost or dial back dialogue independently of music and SFX.
- **Subtitles / Dialogue Text Scale & Positioning in HUD Designer (PC + Android):**
  - Added independent **Subtitles / Dialogue Text** scale, offset, and visibility controls inside the visual **HUD Layout Designer** (for both Ground and Air combat profiles).
- **16:9 Single-Screen New File / Profile Setup & Skippable How-to-Play (PC + Android + NX):**
  - Brought the **New File / Profile & Birthday Entry** flow into a clean 16:9 single-screen layout and added a skip option for the unskippable first-boot **How-to-Play** sequence.
- **Native Menu Scroll-Wheel & Opt-In Mouse Hover (PC):**
  - Added mouse scroll-wheel navigation across KIU's native menus (Pause, Chapter Select, Solo Hub, and dialogs) plus an opt-in **Menu mouse hover** toggle under **Settings → Keyboard & Mouse** (off by default).
- **CLI `--rom` & `--compile-only` Flags (PC):**
  - Added `--rom <path>` to boot directly from any ROM path in place and `--compile-only` to pre-build the AOT cache without opening a window.

### Performance
- **64 MiB Vulkan Slab Suballocator for HD Texture Packs (PC + Android):**
  - Replaced per-texture Vulkan allocations for HD replacement packs with a 64 MiB device-local slab suballocator with live `VK_EXT_memory_budget` tracking, LRU eviction, and automatic OOM recovery — eliminating NVIDIA's 4,096-allocation wall and stuttering on large multi-gigabyte HD texture packs.
- **Instant Perceived Exit to Desktop (PC):**
  - Releases cursor grab, silences audio, and hides the desktop window immediately on Quit/Close/Alt+F4 so background Vulkan pipeline cache saving and SDL3/`libusb` teardown never leave a frozen window on screen, and tightened the gyro worker shutdown wake from `100 ms` to `10 ms`.

### Fixed
- **Chapter 9 Post-Credits White Screen & Chapter 18 Solo Hub Reveal (#56, PC + Android + NX):**
  - Fixed the white-screen freeze during Chapter 9's post-credits sequence and fixed the Chapter 18 Solo Hub reveal sequence.
- **Frame Interpolation & High-Refresh Pacing Overhaul (#60, PC + Android):**
  - Upgraded arbitrary-`t` replay interpolation to triple-buffered replay slots (`REPLAY_SLOTS = 3`), hardened cadence-slip recovery (`[3, 1]` catch-up without dropping twins), and improved pacing on 90 Hz (Steam Deck OLED), 144 Hz, and 240 Hz displays.
  - Fixed a regression where mono mode (`Stereo 3D: Off`) could wait on a skipped right-eye framebuffer and silently fall back to 30 FPS output while displaying high FPS in the HUD.
- **Stereoscopic 3D Overhaul — 300% Depth, Flicker-Free Interpolation & SBS Menus (#58, #59, PC):**
  - Expanded the **3D Depth** slider up to `300%` (with save-state slider sync), eliminated left/right eye cross-matching and flicker under 60/120/144+ FPS interpolation via eye-tagged matching and multi-submit `replay_gen` tracking, raised the replay buffer ceiling to `64 MiB`, and fixed merged menus & `egui` overlays in Side-by-Side / Half-SBS 3D.
- **Boot-Time Truncated ROM Detection & Windows Monitor Panic Guard (PC + Android):**
  - Added fast (`< 1 ms`) RomFS completeness validation on load so incomplete/truncated `.3ds`/`.cci`/`.cia`/`.cxi`/`.zcci` dumps show a clear actionable notice instead of black-screening mid-tutorial, while still allowing validly trimmed ROMs.
  - Guarded Windows `winit` `MonitorHandle` queries against transient `GetMonitorInfoW` panics and filtered Cranelift IR out of the `Copy Bug Report` ring buffer.

## [0.3.8] - 2026-12-05 — No Clever Name

### Fixed
- **macOS Startup Crash (`winit` / SDL3 `hidapi` Re-Entrancy, macOS):**
  - Moved SDL3 gamepad & HIDAPI initialization and polling onto a dedicated persistent worker thread (`zakuro-sdl-pad`) on macOS so SDL3's `IOHIDManager` / `CFRunLoopRunInMode` never re-enters `winit`'s main-thread AppKit event handler during startup or Settings toggles.
- **Imported Save Control & Fire Lockout (#34, #46, #47, #61, PC + Android + NX):**
  - Enforced Kid Icarus: Uprising's canonical right-handed Circle-Pad + Touch-Screen + `L`-to-Fire button mapping directly in `PlayerInput` RAM on every active gameplay tick (USA & EUR, without modifying `01.SAV` on disk or rebuilding the AOT cache), so imported 3DS / Citra / Azahar / `Uprisinghack` saves with non-default in-game control presets work immediately with mouse, keyboard, and controller triggers.
- **RecompLauncher Easy Setup, Packaging & Settings Compliance (PC):**
  - Packaged Windows releases as a single `uprising-recompiled-windows-x64.zip` (containing `uprising-recompiled.exe` + `recomplauncher.json`), added a RecompLauncher-ready `uprising-recompiled-macos-arm64.zip` alongside the notarized `.dmg`, renamed the Switch archive to `UprisingNX-vX.Y.Z-switch.zip`, and switched release creation to draft-until-desktop-builds-finish so RecompLauncher always indexes `recomplauncher.json` for Easy Setup.
  - Fixed `recomplauncher.json` `sprint_mode` / `pad_sprint_mode` enum values (`hold_button` / `toggle_button`), `hud/hud_scale` table path, `widescreen_default_migrated` ensure flag, `.zcci` + European ROM support, and macOS `.app` entry.
  - Preserved pre-configured `settings.toml` keys on first launch, honored `RECOMPLAUNCHER_MODE=bigpicture` on every Big Picture session, disabled SDL background controller polling under `RECOMPLAUNCHER=1` so the launcher's overlay never fights the game, and skipped legacy `./user` save copying when managed by RecompLauncher.
- **Clean Diagnostic Logs & Reports (PC + Android):**
  - Silenced `cranelift_jit` / `cranelift_codegen` `INFO` IR dumps in `zakuro.log` and `Copy Report` so bug reports stay concise and readable, and added the Uprising Recompiled app version alongside the internal Zakuro version.

## [0.3.7] - 2026-12-04 — Lightning Chariot

### Added
- **Multi-Key Combo Bindings & Rebindable Camera Zoom (PC):**
  - Added multi-key combo support (`2–4` simultaneous keys, mouse buttons, or scroll wheel notches — e.g. `Ctrl + Scroll Up`, `Shift + E`, `Ctrl + Left Click`, `Q + E`) across all Keyboard & Mouse bindings, with live chord preview during rebinding, automatic combo-over-single precedence, and release-order misfire protection.
  - Added configurable (and clearable) **Camera Zoom In (Land)** and **Camera Zoom Out (Land)** bindings under **Settings → Keyboard & Mouse**, defaulting to **`Ctrl + Scroll Up`** / **`Ctrl + Scroll Down`**.
- **SDL3 Controller Backend Default & Nintendo Switch 2 USB Support (PC):**
  - Promoted the unified **SDL3 Gamepad + HIDAPI** layer to the default desktop controller & gyro backend (with a toggle in **Settings → Controller** to fall back to the legacy backend) and eliminated startup HID handle races.
  - Enabled `libusb-1.0` across Linux, Windows (statically linked into the standalone `.exe`), and macOS (bundled in `Contents/Frameworks/`) builds with `SDL_HINT_JOYSTICK_HIDAPI_SWITCH2`, activating SDL3's native **Switch 2 Pro Controller, Joy-Con 2, and Switch 2 GameCube USB** support (calibrated sticks and 250 Hz gyro).
- **4:3 CRT / Classic Aspect Ratio Support (#51, PC + Android):**
  - Added **4:3 (CRT / Classic)** (`320×240`) to top-screen aspect ratios and lowered **Match Display (Fill Screen)** clamping to `4:3`, switching top-screen cameras cleanly without touching bottom-screen 3D cameras, shadow maps, or subtitle alignment.
- **Lock-On Only Reposition Dash Toggle (#50, PC + Android):**
  - Added an optional **Lock-on only reposition dash** checkbox in both **Keyboard & Mouse** and **Controller** settings so Pit's close-range blue reposition dash only triggers while actively locked onto a target.

### Performance
- **Major CPU & GPU Speedup — 22% to 42%+ Higher Framerates (PC + Android + NX):**
  - **22–42% faster Vulkan rendering in heavy battles** (measured at 3× resolution with pixel-exact output), cutting CPU-to-GPU draw overhead so higher resolution scales and 60/120/144+ FPS interpolation hold much steadier frame times on PC, Steam Deck, macOS, and Android.
  - **Faster CPU emulation on both x86_64 and ARM64:** Major AOT compiler overhaul (register pinning, VFP caching, fast float-to-int paths, out-of-line cold stubs, and coalesced memory transfers) for lower CPU usage, fewer frame-time spikes, and better handheld/laptop thermals — lockstep verified bit-for-bit across the full ROM.
  - *Note:* First launch after updating performs a quick automatic one-time AOT cache rebuild (`FORMAT_VERSION` 7).

### Fixed
- **Grind Rail Sawtooth Cutouts (`SETEMIT` Winding Bit, PC + Android + NX):**
  - Honored PICA200 `SETEMIT` (`0x2B`) bit 22 triangle winding inversion across all four shader backends (scalar, SIMD, Cranelift JIT, and GLSL), fixing backface-culled sawtooth cutouts on Chapter 11 grind rails and geometry-shader trails.
- **60 FPS Cap Frame Interpolation Oscillations Under `MAILBOX` (#54, PC):**
  - Paced non-blocking `MAILBOX`/`IMMEDIATE` presents before submit and re-anchored cleanly after hitches, eliminating periodic 30 ↔ 60 FPS oscillation windows on 60 Hz displays.
- **Stereo 3D Missing Mirrored HUD & Portraits in Right Eye (#53, PC):**
  - Replayed mirrored top-screen HUD, dialogue portraits, power labels, and title overlays cleanly to the right eye in Stereo 3D without double-stepping layout state.
- **Mouse Cursor Staying Visible on Gamepad Resume (#49, PC):**
  - Automatically hides the mouse cursor (without locking/grabbing) when resuming gameplay with a controller after closing the pause menu or settings, while keeping it visible in menus and on mouse movement.

## [0.3.6] - 2026-12-03 — Wings & Voices

### Added
- **Toggleable Japanese Voice Pack (Undub) Support (PC + Android):**
  - Import a decrypted Undub ROM, retail Japanese KIU ROM, or LayerFS archive in **Settings → Audio & Window** and switch freely between **English** and **Japanese (Undub)** voices without duplicating a 1.6 GB ROM.
  - Preserves the active voice pack RomFS overlay cleanly across user mods on boot.
- **Manual Air Battle Barrel Roll (PC + Android):**
  - Added an optional **Manual barrel roll (Air)** toggle in both **Keyboard & Mouse** and **Controller** settings, backed by a native AOT override (`0x004E3774` USA / `0x004E3844` EUR) that suppresses accidental stick-reversal rolls and lets you barrel roll cleanly in the direction you're holding on pressing **Sprint / Dodge** (while gliding or firing).
- **Land Battle FOV, Camera Zoom-Out & Scroll-Wheel Zoom (#44, #45, PC):**
  - Added **Land FOV offset** (`-10°..+30°`), **Land camera distance** (`0.75×..1.75×`), and optional **Scroll-wheel zoom** (`5%` steps, also available anytime with `Ctrl + Scroll`).
- **Native 3D Reticle Scaling & Switch EU ROM Support (#43, #48, PC + Android + NX):**
  - Scaled KIU's perspective-projected 3D battle reticle natively (`0.50×..1.50×`) across Land, Air, Vehicle, Melee, and Sniper modes.
  - Enabled European (`0004000000030200`) ROM support on Nintendo Switch.
- **Community Tab & In-App Changelog Viewer (PC + Android):**
  - Added the **Community** tab in Settings with Discord / Wiki / GitHub / GameBanana links and a built-in parchment **Changelog** viewer accessible from the **System** tab or by clicking the Title Screen version badge (`v0.3.6 — Wings & Voices`).
- **Opt-In SDL3 Controller Layer Trial & macOS Tuning (PC + macOS):**
  - Added an opt-in **Use SDL Layer (EXPERIMENTAL: USE IF CONTROLLER IS BROKEN)** trial toggle (off by default) to test whether the new SDL3 controller & gyro backend is more stable on your setup, alongside DSU gyro improvements.
  - Added macOS Apple Silicon Game Mode, P-core QoS, App Nap inhibition, and MoltenVK tuning.

### Fixed
- **Multi-Button Mapping Restored:** Restored the ability to map multiple actions (such as Confirm and Dodge) to the same keyboard key or controller button.
- **Smoother Z-Target & Behind-Pit Camera Recenter:** Softened the on-foot Z-target and behind-Pit recenter camera slew curve for a smoother, less abrupt turn.
- **Bottom-Screen Click Release Across Menu Transitions:** Unconditionally releases mouse buttons and bottom-screen touches on mouse-up so clicking a pulled-up bottom-screen menu button (such as **Pause → Exit Chapter**) never leaves a button or touch stuck held down on the next menu.
- **Dual-Screen Stability, HUD Reticle & Solo Wireless:** Fixed dual-screen stability issues, HUD reticle scaling, and solo Together → Nearby bot match wireless switch handling.

## [0.3.5] - 2026-12-02

### Added
- **Visual HUD Layout Designer & Per-Element HUD Customization (Fixes #6, PC + Android):**
  - Added an interactive parchment HUD Layout Designer with authentic ROM-extracted HUD assets (Pit health bar, KIU counters plaque, Air Special Attack Orbs, frosted pickup cards with item names, and clean air combat backdrop).
  - Added Photoshop-style per-element corner resizing (`50%–160%`), separate **Ground Combat** and **Air Combat** HUD profiles (with one-click Copy Ground ↔ Air), unified Designer ↔ GPU scale/position math, independent `[✓]` show/hide checkboxes vs. element selection, and a side-by-side landscape layout for phones and handhelds.
- **Android Beta Port (`beta-builds` Pre-Release):**
  - Added the native Android `GameActivity` beta port (`arm64-v8a` with 16 KB ELF LOAD alignment + `x86_64`), published automatically alongside releases to the rolling [`beta-builds`](https://github.com/Angle-Brackets/UprisingRecompiled/releases/tag/beta-builds) pre-release ([Android Beta Testing & Feedback Discussion #37](https://github.com/Angle-Brackets/UprisingRecompiled/discussions/37)).
  - Includes `libadrenotools` custom Vulkan / Turnip driver loading, **Match Display (Fill Screen)** widescreen, full multi-touch battle controls (floating stick, Fire+Aim or Separate Fire, Toggle Sprint default, physically centered top utility bar with real 3DS `START` Pause + `☰` Recomp menu, direct tap/swipe on the live Powers tablet `‹` / center / `›` & Air Special Orbs, cutout safe-area insets), USB/Bluetooth controllers & external gyro, Stacked Portrait & Secondary Display (`Presentation`) modes, IME bridge, frontend launch intents, haptics, and automatic audio disconnect recovery.
- **Match Display (Fill Screen) Widescreen (PC + Android):**
  - Added `Match Display (Fill Screen)` aspect ratio option to fill 19.5:9 / 20:9 / 21:9 displays edge-to-edge in 3D battles while keeping 2D menus proportioned ≤16:9.
- **DS4Windows DSU UDP Gyro & macOS Bluetooth Switch Controllers (Fixes #35, PC + macOS):**
  - Added DS4Windows / Cemuhook DSU UDP gyro server support.
  - Enabled native HID gamepad decoding & paired Joy-Con (L+R) support for Bluetooth Switch controllers on macOS.

### Fixed
- **Persistent Toggle Sprint & Battle Fire Hardening (Fixes #32, #34, PC + Android):**
  - Consolidated on-foot Sprint modes into `Classic`, `Dedicated Button (Hold)`, and `Dedicated Button (Toggle)` (stays latched between Walking and Sprinting across stops & pauses; Android defaults to `Toggle`).
  - Hardened battle Left-Click and save-state-load fire handling.
- **Global 3DS Battery Icon Removal & Solo Hub Large Heart Pouch Fix (PC + Android + NX):**
  - Globally removed the 3DS top-right battery indicator across battles and menus.
  - Fixed giant 6–7 digit heart sacks in Solo Hub splitting apart so the heart pouch and all digits relocate cleanly together to the top-left.
- **Vulkan Pipeline Cache Persistence & Boot Warmup (PC + Android + NX):**
  - Fixed on-draw Vulkan pipelines not marking the pipeline cache dirty so `.keys` and `vkPipelineCache` persist across launches, and added async boot warmup for core 3DS static blend modes on GPUs without dynamic blend.
- **UI & Updater Polish (PC + Android):**
  - Renamed the desktop `Controls` tab to `Keyboard & Mouse` (fitting all 7 tabs cleanly on one row), greyed out the placeholder `Multiplayer` button, stylized single-line FPS & update/prerelease toasts, and added custom vector update warning triangle icons.

## [0.3.4] - 2026-12-01

### Added
- **Full European (Multi-5) ROM Support (Fixes #24, PC + NX):**
  - Added complete AOT support for the European release (`CTR-P-AKDP`, Title ID `0004000000030200`) with full Multi-5 language support (**English, French, German, Italian, Spanish**), region-aware AOT overrides/hints, baked PICA200 keys, per-region save directories, and Discord chapter tracking.
  - Automatically clamps unsupported system languages on the USA ROM (`0004000000030100`) to English instead of failing to load localized archives, while exposing English, French, and Spanish cleanly on USA.
- **Z3DS Compressed ROM Support (`.zcci` / `.zcxi` / `.zcia`) (Fixes #23, PC + NX):**
  - Added pure-Rust streaming Zstandard (`Z3DS`) decompression for Azahar-compressed `.zcci`, `.zcxi`, and `.zcia` dumps across the ROM picker, setup importer, and game loader.
- **Camera Pan-Down & Camera Modes (Fixes #29, PC):**
  - Fixed ground camera pan-down behavior and added selectable camera modes (**Aim & Pan** vs. **Free-Camera Pan**) so players can look both up and down smoothly with mouse, stick, or gyro.

### Fixed
- **Palutena's Domain vs. Viridi's Domain UI Parity (PC + NX):**
  - Brought **Palutena's Domain** (`010.zrc` Chapter Select & `140.zrc` Gear Hub / `180.zrc` Power Configurator) to full 16:9 merged UI parity with **Viridi's Domain**, with bespoke Palutena Chapter Select framing (clean pastel rainbow ribbon, crisp laurels, intact autumn laurel sprig, and zero cut-off corner ornaments) while keeping Viridi's rose-vine framing untouched.
- **Convert to Hearts & Options → Button Controls Layout + Solo Hub Transitions (PC + NX):**
  - Fixed **Convert to Hearts** (`370/371`) and **Options → Controls → Button Controls** (`200`) false-triggering `SoloHub` and hiding the bottom screen — both now render cleanly side-by-side (`LargeTop`) in both Palutena and Viridi domains.
  - Gated `SoloHub` on 6-vertex bottom-floor confirmation tied to live top-screen freshness so **Arms Altar** and **Idol Toss** exit `SoloHub` cleanly with zero scrambled buttons, and fixed Stereo 3D right-eye transfers double-flushing portrait state (preventing Solo Hub from locking in `LargeTop` and Options from false-triggering Gear Hub under Stereo 3D).
- **Weapon Fusion `Value` Text Alignment (PC + NX):**
  - Widened `adjust_fuse_top` glyph scale bounds so capital `V` in `Value:` scales and aligns cleanly with the rest of the stat block.
- **Steam Deck OLED / 60 Hz FIFO VSync Frame Interpolation Fix (PC):**
  - Fixed `coupled_60` frame skipping under FIFO VSync (e.g., SteamOS Gamescope at 60 Hz) dropping `t = 0.5` interpolated frames on normal asymmetric odd/even 60 Hz pairs (`~20 ms + ~13 ms`).
  - Removed the PC GPU smooth-backoff guard (`PcSmoothGuard`) that silently paused interpolation on borderline GPUs even while holding 60 Hz, so Frame Interpolation strictly honors the user's toggle.

## [0.3.3] - 2026-12-01

### Added
- **Full Uncropped Pause Bottom Screen Overlay (Fixes #21, PC + NX):**
  - When paused in single-screen mode, composites the full `320×240` bottom screen with a gilded border over the top screen so weapon-test / training-mode exit arrows and pause buttons are always visible and clickable (with an **`H`** hide toggle on PC).
- **Rebindable Free Camera Pan & Center Camera Actions (PC):**
  - Added pure `MLKF` free-camera pan and dedicated rebindable **Free Camera Pan** and **Center Camera** bindings for KB+M and optional controller bind.
- **Display & Gameplay Options (PC + NX):**
  - Added `16:10` aspect ratio support, HUD & reticle scaling, land pitch tuning, and menu/modal polish.
- **OpenGL 3.3 Single-Screen Menu Shaders (PC):**
  - Ported the 16:9 single-screen menu shaders to the OpenGL 3.3 backend for parity with Vulkan.
- **Windows XInput Fast-Path & `.zip` Self-Updater (PC):**
  - Added a direct Windows XInput fast-path for instant controller input and `.zip` archive self-update support on Windows.

### Fixed
- **True 60 / 120 / 144 / 240+ FPS Frame Interpolation Overhaul (Fixes #26, PC + NX):**
  - Kept frame interpolation active in `LargeTop` gameplay and across synced self-sampling passes so high-FPS modes no longer feel capped at 30 FPS.
  - Eliminated fast camera/cursor jitter and skeletal limb distortion during rapid mouse flicks and camera shake: raised flick jump thresholds, fixed false jump rejections on rigid view-matrix rotations far from origin and double-buffered targets, interpolated CPU-placed 16:9 reticles/HUD in >60 FPS replay, added column-orthogonal `3×4` matrix matching, atomic shared bone-palette validation, `bool_uniforms` reachability pruning, world-space skeletal coherence, and `before`+`now` leftover bone slot isolation.
  - Added PC GPU smooth-backoff guard, precise 60+ FPS pacing, and gated high-res integrated GPU defaults to Apple Silicon and modern RDNA3/Arc iGPUs.
- **Blue Reposition Dash Restored Under Mouse & Controller Look (Fixes #25, PC + NX):**
  - Keeps Pit's ground reticle-active flag set during mouse/stick/gyro look so tapping movement triggers the blue reposition dash without needing Z-Targeting. Bumps AOT `FORMAT_VERSION` to `4` (one-time AOT cache rebuild on first launch).
- **Default KIU Bindings, Rebinding & Camera Snap Polish (PC + NX):**
  - Defaulted Fire (`L`) to **Left Click** (with `Space` as `ZL` alt fire) and **Right Click** to Z-Target / recenter camera instead of D-Up attack, made LMB rebinding discoverable, resolved controller rebind collisions, mirrored `gilrs` held state, and canceled behind-Pit snap immediately on look input.
- **Bow Trails & Kernel `svc 0x70` (PC + NX):**
  - Fixed missing bow trails and implemented `svc 0x70`.
- **Windows Shared-Font Fallback (PC):**
  - Added `segoeui.ttf` and `arial.ttf` fallbacks (and allowed standalone Latin system fonts) so Windows PCs without Japanese supplemental fonts render crisp 4× HD vector text instead of falling back to the blocky 8×8 bitmap font.

## [0.3.2] - 2026-12-01

### Fixed
- **New File / Nickname Software Keyboard (`swkbd`) Softlock (Fixes #18):**
  - Stopped per-frame pad-navigation focus clearing from stealing keyboard focus away from the active `Keyboard` text box.
  - Fixed two-button `swkbd` button slot mapping so Kid Icarus: Uprising displays **`Cancel` / `Confirm`** instead of `"DUMMY"`.
  - Blocked emulator hotkeys and gameplay input while `swkbd` is open, wiring `Enter` to confirm and `Esc` to cancel cleanly.

## [0.3.1] - 2026-11-30

### Added
- **Built-In Mod & HD Texture Pack Manager (`Settings → Mods`):**
  - Per-mod library with enable/disable checkboxes, priority load order, live Vulkan texture-pack hot-reload, drag-and-drop archive/folder auto-unwrapper, GameBanana browser & URL importer, and 1-click legacy migration.
- **Full RecompLauncher Support:**
  - Ships schema-validated `recomplauncher.json` inside Windows `.zip`, Linux `.tar.gz`, and macOS `.dmg` releases with Easy Setup, 15 live synced settings, ReShade Looks, and managed `saves`/`mods`/`logs` folders.

### Fixed
- **HD Dialogue Portrait Transparency:** Fixed dark rectangular backgrounds around mirrored top-screen dialogue portraits when using Citra/Azahar HD ETC1 texture packs.

## [0.3.0] - 2026-11-29

### Added
- **Native 16:9 Widescreen & 21:9 Ultrawide Support (Default 16:9):**
  - Expanded 3D perspective rendering for 16:9 and 21:9 with aspect-compensated 2D battle HUD, reticles, portraits, subtitles, and title logo so nothing stretches on widescreen/ultrawide displays (`5:3 (Original 3DS)` remains selectable in **Settings → Graphics**).
  - Automatically migrates existing `v0.2.x` configs once to `16:9 Widescreen` while preserving any subsequent manual choice of `5:3`.
- **Portable / Local Storage Mode (Closes #11, #12):**
  - Auto-detects Portable mode via `portable.txt`, `portable/`, or `--portable`, keeping saves, ROM, caches, logs, and `settings.toml` self-contained beside the executable with zero writes to AppData/System folders.
  - Added a first-run Portable toggle on the KIU setup screen and a **Settings → System → STORAGE** switcher with background migration, copy-before-delete safety guards, and optional AppData cleanup.
- **Dedicated On-Foot Sprint / Dodge Modes — Independent for KB+M & Controller (Closes #7):**
  - Added separate **Classic / Hold Button / Toggle Button** Sprint & Dodge modes in **Settings → Controls** (KB+M) and **Settings → Controller** (Gamepad), disabling accidental stick-flick / WASD snap dashes on foot when a dedicated button is selected.
  - Clarified stick-click labels (`L3 (Click Stick)` / `LS (Click)` / `L3 (Click)`) across all button label styles.
- **Simultaneous Mouse/Trackpad + Controller Input & Bindable Extra Mouse Buttons (Closes #8):**
  - Moving or aiming with a mouse, Steam Deck trackpad, or absolute pointer now merges seamlessly with controller sticks, gyro, triggers, and buttons on the same frame without canceling each other.
  - Added bindable `Mouse 4`, `Mouse 5`, `Middle Click`, `Right Click`, `Scroll Up`, and `Scroll Down` bindings in **Settings → Controls**.
- **Full Controller Menu Navigation:**
  - Open and navigate Pause & Settings menus completely with a controller (`Select` / `Minus` / `Home`, D-pad/left stick, `LB`/`RB` tab switching, ComboBox popups, and sliders).
- **Nintendo Switch Joy-Con (L/R), Wii Remote / Wii Remote Plus, & Absolute Pointer Aiming (#14):**
  - Added **absolute pointer aiming** (`WindowEvent::CursorMoved` with unlocked hidden cursor) so **Mayflash DolphinBar (Mode 1/2), `xwiimote`, Steam Input "Mouse Region", lightguns, and drawing tablets** aim smoothly alongside Nunchuk movement.
  - Added **PC Joy-Con (`057E:2006` Left & `057E:2007` Right)** `0x30` gyro + HID support with proper Right Joy-Con axis normalization and Right-over-Left priority.
  - Added native **Wii Remote / Wii Remote Plus (`057E:0306` / `0330`)** IR camera & MotionPlus support via both Linux `hid-wiimote` `evdev` and raw HID, plus automatic docked Steam Deck IMU yielding whenever an external gyro/IR controller connects.
- **Separate Air & Land Aim Inversion:**
  - Independent Horizontal & Vertical aim inversion toggles for **Air** and **Land** battles across mouse, controller stick, and gyro (with automatic migration of legacy invert settings).
- **Crisp 4× Native-Vector HD Shared Font Sheets (PC):**
  - Lazily rasterizes `1024×1024` 8-bit anti-aliased vector font sheets on desktop for razor-sharp text at 1080p/1440p/4K (behind user texture packs; gated off on Nintendo Switch to keep Switch RAM & threading untouched).
- **Rich Discord Presence & Clickable GitHub Link:**
  - Live chapter titles across all 25 Solo chapters (USA/EUR/JPN), Air / Land / Vehicle / Paused battle phases, menu hub states, Flatpak/Snap Discord IPC socket detection, and a clickable **View on GitHub** button.
- **Clean-Room Wing Icons & Runtime ROM Icon:**
  - Replaced repository box-art icons with a clean-room wing SVG and runtime 256×256 Pit-on-Angel-Land icon extracted from the user's own ROM, plus automatic Linux Wayland dock/taskbar `.desktop` icon registration.

### Fixed
- **SteamOS / ROG Ally Launch Compatibility & Linux `GLIBC <= 2.31` (#9):**
  - Built Linux releases inside `rust:1.95-bullseye` (`GLIBC_2.30`, compatible with SteamOS 3.4–3.8 native, forced Steam Linux Runtime 3.0 `sniper`, Ubuntu 20.04+, Debian 11+, Bazzite, and Arch).
  - Fixed hardcoded Vulkan `CompositeAlphaFlagsKHR::OPAQUE` (now selects a surface-supported composite alpha mode) and relaxed OpenGL fallback configs for Gamescope/Wayland surfaces.
- **Steam Deck / AMD Diagonal Line Artifact (Closes #8):**
  - Disabled desktop self-sampling `feedback_loop` on AMD RADV / desktop Vulkan GPUs, eliminating the diagonal line across the viewport.
- **Windows DualSense, 8BitDo Switch Mode, & Steam Deck Linux Gyro (Closes #13):**
  - Deferred `Gilrs::new()` until window creation (wrapped in `catch_unwind` for Wine/Proton) and decoded DualSense, DualShock 4, and Switch Pro / 8BitDo Switch-mode buttons & 12-bit sticks directly via native HID on Windows.
  - Fixed Steam Deck Linux gyro by selecting USB HID interface `2`, correcting `0x09` report gyro byte offsets, and waking sleeping Deck IMUs via `0x87`.
  - Hardened cross-platform controller & gyro handling (Switch Pro pitch/roll-to-yaw parity, DS4 BT IMU init, Windows BT DualSense `0x01` disambiguation, gyro delta discard while paused/unfocused, BT disconnect release, and time-based bias calibration).
- **Dialogue & Power Text Cutoff:**
  - Adjusted shared font metrics (`EM = 17.5`, `HOST_BASELINE = 18`, `.floor()`/`.ceil()` horizontal spans) and power-label / subtitle quads so descenders (`g, j, p, q, y`) and long power names never clip.
- **Wayland Fullscreen Mode:**
  - Fixed **Fullscreen** mode on Wayland using native `xdg_toplevel::set_fullscreen` (`Fullscreen::Borderless`) instead of `winit`'s no-op `Fullscreen::Exclusive`, with automatic fallback on X11/Windows if exclusive mode is rejected.

## [0.2.2] - 2026-11-29

### Fixed
- **Controller Right Stick Moving Pit (Desktop):** Consumed the 3DS Circle Pad Pro C-stick (`input.c_stick_x` / `input.c_stick_y`) on desktop so *Kid Icarus: Uprising*'s built-in left-handed Circle Pad Pro handler never moves Pit while aiming with the right stick.
- **Nintendo Switch Pro Controller Gyro Aiming (Desktop):**
  - Sent required neutral rumble bytes (`[0x00, 0x01, 0x40, 0x40, ...]`) with Switch Pro subcommands and added a USB HID handshake fallback (`0x80 0x02` / `0x80 0x04`) for Windows & macOS.
  - Ignored all-zero `0x30` IMU payloads so disabled-IMU frames never poison bias calibration, automatically re-enabled IMU (`0x40 0x01`) when Linux `hid_nintendo` leaves it asleep, and fixed Switch Pro roll-to-yaw sign (`-gz - ROLL_BLEND * gx`).

### Added
- **Invert Horizontal Aim Option:** Added **Invert horizontal aim** toggles right above **Invert vertical aim** in both **Settings → Controller** (`pad_invert_x`) and **Settings → Controls** (`invert_aim_x`).

## [0.2.1] - 2026-11-29

### Fixed
- **Windows & All-Platform High-FPS (>60 FPS) Frame Pacing:**
  - Enabled Windows 1 ms system timer resolution (`timeBeginPeriod(1)` RAII guard) and tuned spin-tail headroom so `90 / 120 / 144 / 165 / 240 FPS` caps no longer oversleep on Windows' default 15.6 ms timer tick.
  - Phase-locked arbitrary-`t` 3D interpolation (`replay_start`) to the scheduled 30 Hz cadence with catch-up clamping and `(epoch, t)` replay deduplication, eliminating periodic 33 ms micro-stutters and preventing `Uncapped` mode from flooding the GPU queue.
- **Simplified Chinese Shared Font Support (Fixes #4):**
  - Added Simplified Chinese CJK characters (`kiu_cn_chars.txt`, thanks to `@jinchongr117-collab`) to the 3DS shared font stand-in (`8,180` glyphs, comfortably within `BLOCK_LIMIT`).
  - Added automatic Simplified Chinese fallback font loading across all four platforms: `PlSharedFontType_ChineseSimplified` on Nintendo Switch, `msyh.ttc`/`simhei.ttf` on Windows, `PingFang.ttc`/`STHeiti` on macOS, and `NotoSansCJK` SC subfont / `fc-match :lang=zh-cn` on Linux.

## [0.2.0] - 2026-11-28

### Added
- **Native PC & macOS Port (`uprising-recompiled`):** Self-bootstrapping ahead-of-time (AOT) recompilation of *Kid Icarus: Uprising* now runs natively on **Windows (x64)**, **macOS (Apple Silicon `arm64`)**, and **Linux / Steam Deck (x64)** alongside **Nintendo Switch**.
  - **x86-64 AOT Backend:** Direct ARMv6K / Thumb-1 / VFPv2 → x86-64 compiler (`zakuro/crates/zakuro-aot/src/compiler_x64/`) with 1.0× instruction deduplication, direct-mapped icache, and fast first-launch ROM compilation.
  - **macOS Apple Silicon Support:** Native `MAP_JIT` + `pthread_jit_write_protect_np` + 16 KiB page support, bundled `MoltenVK >= 1.3.0` (`VK_KHR_portability_enumeration` / `VK_KHR_portability_subset`), `.app` + `.dmg` bundler (`scripts/pc/build-macos.sh`), Hardened Runtime entitlements, and automated Apple Developer ID signing + notarization in CI.
  - **Up to 16× HD Upscaling & Hardware-Aware Defaults:** Vulkan 1.3 renderer with automatic first-launch quality/resolution profiling matched to your GPU class and monitor resolution.
  - **High-Refresh & Uncapped FPS (`30 / 60 / 90 / 120 / 144 / 165 / 240 / Uncapped`):** Selectable FPS limit in **Settings → Graphics** backed by a double-buffered arbitrary-`t` GPU 3D frame interpolation engine that renders smooth intermediate 3D frames on the fly while keeping emulation speed and audio locked to 1×.
  - **Display Modes (`Windowed`, `Windowed Borderless`, `Fullscreen`):** Full window-mode selector in **Settings → Graphics** and **Audio & Window** (`F11` / `Alt+Enter` toggle) with proper Wayland/desktop size and decoration restoration on exiting fullscreen.
  - **Keyboard + Mouse, Twin-Stick & Native HID Gyro Aiming:** Direct 1:1 mouse aiming (`WASD` move, `LMB` fire, `Hold RMB` camera view, `Middle Click` / `R` camera level & Z-target, `T` center reticle, `F` use power, scroll cycle powers, rebindable `F2` toggle bottom screen), Switch-parity twin-stick + Z-targeting (`L`/`ZL`/`ZR` fire), and native HID gyroscope support (`hidapi`) for DualSense, DualShock 4, Switch Pro, and Steam Deck controllers.
  - **Unified Kid Icarus Parchment UI:** Animated 5-tab Settings screen (`Graphics`, `Audio & Window`, `Controls`, `Controller`, `System`) with action-first keyboard & controller bindings, live stick/deadzone visualizer, auto-detected button glyph styles (`Xbox` / `PlayStation` / `Nintendo`), first-launch ROM importer, and in-game `Esc` Pause menu.
  - **In-App 3DS Save Importer/Exporter:** Import/export decrypted `.SAV` files or Checkpoint/Citra folders from **Settings → System → Save Data** with automatic timestamped backups, validation, non-blocking OS file pickers, and instant reload.
  - **Cross-Platform Desktop Auto-Updater:** Silent startup update check and one-click in-app updates (Linux `.tar.gz` with `ldd` pre-flight check, Windows `.exe`, signed+notarized macOS `.dmg`) with Stable and opt-in Pre-release channels.
- **3-Platform Desktop CI:** GitHub Actions (`tag-build.yml`) builds Linux (`ubuntu-24.04` / `glibc <= 2.39`), Windows x64, and signed+notarized macOS Apple Silicon `.dmg`, and runs native Apple Silicon `zakuro-aot` tests on `macos-15`.

### Fixed
- **Fresh-install "Select a Mii." progression & deadlock (PC & Nintendo Switch):**
  - Automatically seeds a valid default console Mii database (`CFL_DB.dat` / `CFL_OldDB.dat`) and `frd:u::GetMyMii` using your configured Player Nickname when no Mii exists, so brand-new installs can create new save files immediately without needing a dumped 3DS NAND.
  - Fixed `APT::IsRegistered(0x401..=0x4FF)` returning `true` prematurely before `PrepareToStartLibraryApplet`, which caused KIU's Mii Selector (`0x402`) flow to deadlock on a blank bottom screen waiting for `SIGNAL_RESPONSE`.
- **5 AArch64 AOT compiler correctness fixes (benefits both Nintendo Switch and Apple Silicon):**
  - `STREX*` now unconditionally clears the exclusive monitor on both pass and fail.
  - `UMULLS` / `SMULLS` / `UMLALS` / `SMLALS` no longer corrupt guest `CPSR.C` when testing the 64-bit zero flag.
  - Added `STALE_PTR` checks on function entry so patched/stale direct-called and tail-jumped callees unwind cleanly after `LoadedAot::check()`.
  - Lowered `VCVTR` natively via `FRINTI` + `FCVTZS`/`FCVTZU` (honoring `FPSCR.RMode` and `FPSCR.FZ` with zero interpreter fallbacks).
  - Isolated host `FPCR` across `LoadedAot::enter` and Rust helper calls.

---

## [0.1.3] - 2026-11-26

### Fixed
- **1-line & chapter-intro battle subtitle alignment:** Fixed a regression from `v0.1.1` where short/medium single-line subtitles (narrower than `200 px` or shorter than `20 px`) were rejected by `is_top_subtitle_quad` and left-aligned instead of centered. Also made 512×128 glyph line tracking (`note_text`) unconditional and preserved `text_lines` across transitions/pauses so the opening subtitle of a chapter, post-cutscene lines, and mid-dialogue pauses stay centered while keeping Chapter End bonus labels untouched.
- **Arms Altar Redeem Hearts blackout:** Fixed a false-positive in Chapter Select detection (`chapter_step`) that triggered prematurely on `512x256 Etc1` → `128x128 Etc1A4` when hovering **Redeem Hearts** (*Buy weapons.*) in Arms Altar, blacking out the temple background and squishing the buttons. Chapter Select now waits for its `256x64 Etc1` stage preview banner before activating.

### Documentation
- Added a minimalist Switch controls diagram (`docs/controls.svg`) to `README.md`.

---

## [0.1.2] - 2026-11-25

### Added
- **Minecraft-style `versions.json` manifest:** In-app Switch auto-updater now reads `versions.json` directly from the rolling `snapshots` archive release (avoiding GitHub REST API rate limits, with automatic fallback to the GitHub Releases API).
- **In-app Version History picker:** Added **Settings → Save & System → Version history** to browse past official releases (and archived snapshots on the Pre-release channel) and upgrade or roll back directly on the Switch.
- **Rolling `snapshots` pre-release archive:** Consolidated pre-release / RC binaries under a single rolling `snapshots` pre-release with `scripts/snapshot.sh`.

---

## [0.1.1] - 2026-11-25

### Fixed
- **Land Battle Y-axis inversion (#1):** Pushing the right stick or tilting the gyro upward on foot now consistently aims upward.
- **Orbit & air-battle reticle stability:** Suppressed idle auto-centering and orbit screen-follow drift so the crosshair stays locked on target while strafing or orbiting (including the Chapter 25 Great Sacred Treasure battle).
- **Chapter End bonus alignment:** Prevented Chapter End bonus labels from being intercepted and shifted by battle subtitle centering.

### Added
- **Separate Air & Ground Invert Y settings:** Independent **Invert Y (air)** and **Invert Y (ground)** toggles in **Settings → Controls** with automatic migration of existing `settings.ini` values.
- **Upgraded Z-targeting & split recenter controls:** Split **R** (Quick Turn / 2-tier Z-targeting + reticle center), **Y** (reticle-only center on foot), and **L3** (behind-Pit camera + reticle center).
- **Merged 16:9 in-battle Pause screen:** Main Pause, Options/Controls/Volume, Quit Confirmation, and Remove Display (photo mode) render seamlessly over the frozen top screen.
- **Opt-in Pre-release update channel:** Added **Settings → Save & System → Update channel** (`Stable` vs `Pre-release`).

---

## [0.1.0] - 2026-11-24

### Added
- First public release of **UprisingNX**: self-bootstrapping ARMv6K → AArch64 AOT recompiler on Nintendo Switch, native 16:9 presentation, dual-stick + gyro aiming, 2-zone Z-targeting, baked-in 493-key PICA200 shader warmup, 3DS save import/export, and in-app OTA auto-updater.

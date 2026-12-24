<p align="center">
  <img src="docs/logo.png" alt="Kid Icarus: Uprising Recompiled" width="460">
</p>

<h1 align="center">Kid Icarus: Uprising Recompiled</h1>

<p align="center">
  <a href="https://recomplauncher.com/game/uprisingrecompiled"><picture><source media="(prefers-color-scheme: dark)" srcset="https://recomplauncher.com/assets/press/launcher/badge-light.svg"><img alt="Get it on RecompLauncher" src="https://recomplauncher.com/assets/press/launcher/badge-dark.svg" height="28"></picture></a>
  &nbsp;
  <a href="https://quiverlauncher.com/apps/kid-icarus-uprising-kid-icarus-uprising-recompiled"><img alt="Available on Quiver Launcher" src="https://quiverlauncher.com/badges/available-on-quiver.png" height="28"></a>
  &nbsp;
  <a href="https://playported.com/ports/2603-kid-icarus-uprising/"><img alt="Listed on PlayPorted" src="https://playported.com/badge.svg" height="28"></a>
  &nbsp;
  <a href="https://discord.gg/tuH9AXZ5bU"><img alt="Discord — Updates & Releases" src="https://img.shields.io/badge/Discord-Updates%20%26%20Releases-5865F2?style=for-the-badge&logo=discord&logoColor=white" height="28"></a>
</p>

**Kid Icarus: Uprising Recompiled** (`Angle-Brackets/UprisingRecompiled`) is an open-source, native static recompilation PC, macOS, Linux / Steam Deck, Nintendo Switch, and Android port of *Kid Icarus: Uprising* (Nintendo 3DS).

No emulator setup, no external C compiler, and no copyrighted game files shipped—just drop in your own legally dumped, decrypted **USA**, **European**, or **Japanese** ROM on first launch and it compiles to native machine code in seconds.

- **Widescreen & Ultra HD:** Native **16:9 Widescreen** & **21:9 Ultrawide**, **Land Battle FOV & camera zoom-out**, native **3D reticle scaling**, single-screen menus/HUD, **4× vector HD fonts**, and up to **16× resolution (6400×3840)** with **16× AF**
- **Online & Local Multiplayer (Together Mode):** Play **Light vs. Dark** and **Free-for-All** with up to **6 players** across Windows, macOS, Linux / Steam Deck, and Android (**USA ↔ EUR cross-region**, zero port forwarding) via **IP-protected Public Rooms**, **Invite Codes**, **LAN**, or legacy **Citra / Azahar** servers — complete with a rebuilt 16:9 Together UI & HUD
- **High-FPS Playback:** Smooth GPU frame interpolation up to **240+ FPS / Uncapped** with authentic 1× game physics and audio
- **Modern Controls:** Native **mouse & keyboard**, twin-stick + hardware **HID & DSU gyro** (**DualSense, DS4, Switch Pro, Joy-Con L/R, Wii Remote + Nunchuk, Steam Deck**), **Z-targeting**, optional **Manual Air Battle Barrel Roll**, multi-button mapping, and independent KB+M/controller sprint modes
- **Japanese Voice Pack (Undub) Support:** Import a decrypted **Undub ROM**, retail **Japanese KIU ROM**, or **LayerFS voice pack** in **Settings → Audio & Window** and switch freely between **English** and **Japanese (Undub)** voices without duplicating a 1.6 GB ROM
- **Built-In Mod & Texture Pack Manager:** Drag-and-drop `.zip`/folder import, priority load order, **live Vulkan texture pack hot-reload**, and a built-in **GameBanana** browser
- **Quality of Life:** **RecompLauncher** & **Quiver Launcher** support, **Portable / Local Mode**, **3DS save import/export**, **Rich Discord Presence**, in-app **Changelog** viewer, and one-click auto-updates

---

## Showcase

### Native 3DS (240p) vs 16× Ultra HD (6400×3840 + 16× AF)

![1x Native vs 16x Ultra HD comparison](docs/screenshots/pc_1x_vs_16x.jpg)

- **[Watch v0.2.0 Gameplay Demo on YouTube →](https://www.youtube.com/watch?v=3rUEIiP0EBU)**
- **[Watch Switch Gameplay Demo on YouTube →](https://www.youtube.com/watch?v=jP63aGFbcz8)** *(Recorded on an earlier Switch build; v0.2.0 adds the full native Windows, macOS, and Linux / Steam Deck port alongside Switch.)*

| Unified 16:9 Title Screen | Unified 16:9 Air Battle & HUD |
| :---: | :---: |
| ![Title Screen](docs/screenshots/title_screen.jpg) | ![Air Battle HUD](docs/screenshots/air_battle_hud.jpg) |

| First-Launch Drag-and-Drop Setup | Graphics, Window Modes & High FPS |
| :---: | :---: |
| ![First-Launch ROM Setup](docs/screenshots/pc_setup_rom.png) | ![PC Graphics Settings](docs/screenshots/pc_settings_graphics.png) |

| Action-First Keyboard & Mouse Controls | Controller, Gyro & Deadzone Tuning |
| :---: | :---: |
| ![PC Keyboard & Mouse Controls](docs/screenshots/pc_settings_controls.png) | ![PC Controller Settings](docs/screenshots/pc_settings_controller.png) |

| 3DS Save Import & One-Click Updates | Switch In-Game Video Settings |
| :---: | :---: |
| ![PC Save Import & Auto-Updater](docs/screenshots/pc_settings_system.png) | ![Switch Video Settings](docs/screenshots/settings_video.png) |

---

## What You Need Before Installing

> **Game File Required (All Platforms):** You need a legally dumped, **decrypted USA, European, or Japanese** copy of *Kid Icarus: Uprising* (`.3ds`, `.cci`, `.zcci`, or `.cia` — USA Title ID `0004000000030100`, EU Title ID `0004000000030200`, JP Title ID `0004000000030000`).
> - Encrypted dumps won't work—decrypt them on your 3DS first using GodMode9.
> - **Japanese ROM & Undub Voices Supported:** Standalone decrypted **Japanese** ROMs (*Shin Hikari Shinwa: Palutena no Kagami*, `0004000000030000`) work directly as the base game across PC, Android, and Switch. You can also import a decrypted **Undub ROM**, retail **Japanese KIU ROM**, or **LayerFS voice archive** in **Settings → Audio & Window → Voice Language** to toggle cleanly between English and Japanese voiceovers on USA/EUR ROMs.

---

## How to Install & Play

### Windows, macOS & Linux / Steam Deck

1. **Download the latest release** from **[GitHub Releases](https://github.com/Angle-Brackets/UprisingRecompiled/releases)** *(or install directly through **[RecompLauncher](https://recomplauncher.com/game/uprisingrecompiled)** or **[Quiver Launcher](https://quiverlauncher.com/apps/kid-icarus-uprising-kid-icarus-uprising-recompiled)** with automatic updates)*:

   | Platform | File to Download | How to Run |
   | --- | --- | --- |
   | **Windows (64-bit)** | `uprising-recompiled-windows-x64.exe` *(or `.zip` with `recomplauncher.json`)* | Double-click to run *(needs an up-to-date Vulkan 1.3 GPU driver)* |
   | **macOS (Apple Silicon M1/M2/M3/M4)** | `uprising-recompiled-macos-arm64.dmg` | Open the `.dmg`, drag **Kid Icarus Uprising Recompiled.app** to **Applications**, and launch |
   | **Linux / Steam Deck / SteamOS (64-bit)** | `uprising-recompiled-linux-x64.tar.gz` | Extract the archive and run `./uprising-recompiled` *(built for `GLIBC <= 2.31`; works natively on SteamOS 3.4+ & Steam Linux Runtime)* |

2. **Drop in your ROM (one-time setup):** On first launch, click **Select Decrypted ROM**—or just drag and drop your `.3ds`, `.cci`, `.zcci`, or `.cia` file (USA, European, or Japanese) right onto the window. Want everything kept in one folder? Toggle **Portable / Local Mode** right on the setup screen before importing.
3. **Play!** Resolution and graphics presets are automatically tuned for your GPU on first launch, with **16:9 Widescreen** enabled by default.
   - Press **`Esc`** (or controller **`Select` / `Minus` / `Home`**) at any time to open **Pause & Settings** (graphics, widescreen, FPS limit, window mode, controls, **Mods & Texture Packs**, saves, portable storage, and updates).
   - Press **`F11`** to toggle fullscreen, **`F2`** to peek at the 3DS bottom screen, and **`P`** (or controller **`Start`**) to pause or skip cutscenes.

<details>
<summary>Where are desktop saves, settings, and cached data stored? (Standard, Portable & RecompLauncher Mode)</summary>

**Standard Mode (default):**
- **Windows:** `%APPDATA%\zakuro\`
- **macOS:** `~/Library/Application Support/zakuro/`
- **Linux / Steam Deck:** `~/.local/share/zakuro/` *(settings in `~/.config/zakuro/settings.toml`)*

**Portable / Local Mode (zero AppData writes):**
- Enable via the **first-run setup toggle**, **Settings → System → Storage** (with safe one-click migration & optional AppData cleanup), by placing a `portable.txt` file or `portable/` folder next to the executable, or by launching with `--portable`.
- Keeps your ROM, saves, AOT & shader caches, logs, and `settings.toml` self-contained inside `<app_folder>/portable/`.

**RecompLauncher Mode:**
- When started through **[RecompLauncher](https://recomplauncher.com/game/uprisingrecompiled)**, all saves, settings, mods, caches, and logs automatically stay in the launcher's managed data folder (`RECOMPLAUNCHER_DATA`), your ROM is read directly in place (Easy Setup), and updates are handled cleanly by the launcher.

</details>

---

### Android *(Beta)*

> **Beta Status:** Android support is currently in **Beta** — performance and visual accuracy vary across SoCs and Vulkan drivers. Please share device compatibility notes, feedback, and bug reports in the **[Android Beta Testing & Feedback Discussion (#37)](https://github.com/Angle-Brackets/UprisingRecompiled/discussions/37)**.

1. **Download the Beta APK:** Grab the latest `uprising-recompiled-android-arm64-v8a.apk` (Android 11+, `arm64-v8a`, 16 KB page-size aligned) from the direct download link posted in **[Android Beta Testing & Feedback Discussion (#37)](https://github.com/Angle-Brackets/UprisingRecompiled/discussions/37)** *(kept off GitHub Releases intentionally while Android remains in beta)*.
2. **Install & import your ROM:** Open the `.apk` on your Android phone or handheld, launch **Kid Icarus: Uprising Recompiled**, and select your legally dumped, **decrypted USA, European, or Japanese** ROM (`.cci`, `.3ds`, `.zcci`, or `.cia`) through the file picker—it compiles once on first launch.
3. *(Optional — Snapdragon / Adreno devices)* Open **`☰` → Settings → Graphics → Pick Custom Driver (`.zip` / `.so`)** to load a Mesa Turnip driver via `libadrenotools`.

**What's supported in the Android Beta:**
- **Native Vulkan & Custom Drivers:** Native Vulkan rendering with persistent pipeline caching, in-app Turnip / custom `.zip` & `.so` driver loading (`libadrenotools`), and **Match Display (Fill Screen)** edge-to-edge widescreen for 19.5:9 / 20:9 / 21:9 screens.
- **Multi-Touch Battle Controls:** Floating virtual stick, Fire+Aim ring (or **Separate Fire** pill), **Toggle Sprint** by default, optional **Free Cam** toggle, display-cutout safe areas, customizable scale/opacity/left-handed mirroring, a physically centered top utility bar (**`Pause`** = real 3DS `START`, **`☰`** = Recomp Settings, **`Recenter`**, **`Bottom`**), and **direct tap/swipe on the live Powers tablet (`‹` / center / `›`) & Air Special Attack Orbs**.
- **Visual HUD Layout Designer:** Reposition and resize individual HUD elements (`50%–160%`) with separate **Ground Combat** and **Air Combat** profiles and a side-by-side landscape mobile layout.
- **Controllers, Gyro & Dual-Screen Handhelds:** USB & Bluetooth gamepads (automatically hides touch overlay in `Auto` mode), API 31+ external controller gyro and device gyro, **Stacked Portrait** orientation, **Secondary Display** (`Presentation`) output with touch input, frontend launch intents (**ES-DE**, **Daijishō**, **Beacon**), soft-keyboard (IME) input, haptics, automatic audio recovery, and built-in `beta-builds` update notifications (**Settings → System → Updates**).

---

### Nintendo Switch (`UprisingNX`)

1. **Extract to your SD card:** Download `UprisingNX-vX.Y.Z.zip` from **[GitHub Releases](https://github.com/Angle-Brackets/UprisingRecompiled/releases)** and extract the `switch/` folder onto the root of your Switch SD card.
2. **Copy your decrypted US ROM** into:
   ```text
   sdmc:/switch/uprisingnx/rom/
   ```
   Any filename works (for example, `baserom.cia` or `kiu.3ds`).
3. **Open via Title Override:** On your Switch HOME Menu, **hold `R` while launching any installed game** to open the Homebrew Menu with full memory access (Album / Applet mode will not work), then select **UprisingNX**.
   - **First launch:** Compiles your ROM right on the Switch (~30–60 seconds with a progress bar) and saves the result to your SD card.
   - **Every launch after that:** Loads straight from the cache with no waiting.

![First-Time On-Switch AOT Setup](docs/screenshots/first_launch_aot.png)

<details>
<summary>Switch SD Card Folder Layout</summary>

```text
sdmc:/switch/uprisingnx/
├── uprising_nx.nro                         # Switch homebrew executable
├── settings.ini                            # Auto-generated settings
├── rom/
│   └── baserom.cia                         # Your decrypted US 1.0 ROM (.cia/.3ds/.cci)
├── cache/
│   └── aot_v1_0004000000030100_*.bin       # On-console compiled AArch64 cache
├── save/
│   ├── import/                             # Drop 3DS saves here to auto-import
│   └── export/                             # Exported 3DS-compatible backups
└── data/
    ├── cache/pipelines/                    # Cached Tegra Vulkan shaders
    └── user/savedata/0004000000030100/     # Live save data
```

</details>

---

## Online & Local Multiplayer (Together Mode)

Play **Light vs. Dark (3v3)** and **Free-for-All** with up to **6 players** online or on the same Wi-Fi — **no router setup or port forwarding required**.

- **Cross-Platform & Cross-Region:** Players on **Windows, macOS, Linux / Steam Deck, and Android** can all play together seamlessly, even if some players have a **USA** ROM and others have a **European** ROM.
- **Privacy First:** Public Rooms and optional private Invite rooms are **IP Protected** (routed through encrypted cloud relays so nobody ever sees your IP address), and invite codes stay hidden by default for streamers.
- **Platform Note:** Online multiplayer is currently supported on **Windows, macOS, Linux / Steam Deck, and Android**. Nintendo Switch is offline/local-only for now, and **Pretendo Online** (for playing with real 3DS consoles) is planned for a future update.

### How to Play Together in 2 Quick Steps

> **Why "Nearby"?** The Multiplayer menu links everyone in your room together as if your consoles were sitting next to each other on the couch — so inside the game itself, you always pick **Together → Nearby** *(not "Far Away")*.

1. **Join or Host a Room:** Press **`Esc`** on keyboard (or **`Select` / `Minus`** on controller) and click **Multiplayer**. Set your **Nickname** at the top (it saves automatically and shows up as your in-game name in Together matches!), join or create a room, then click **Back to Game**.
2. **Start a Match in Together → Nearby:** From the game's main menu, open **Together → Nearby**. One player creates a match (**Create Group**), and everyone else in the room picks **Join Group** to hop straight into the lobby!

### Choosing How to Connect

| Public Rooms *(Browse & Join or Create)* | Invite / Friends *(Private Rooms & IP Privacy)* |
| :---: | :---: |
| ![Multiplayer Public Rooms](docs/screenshots/mp_public_rooms.png) | ![Multiplayer Invite and Friends](docs/screenshots/mp_invite_friends.png) |

| Connected Room Lobby *(Invite Code, Live Ping & Host Controls)* | Local Network *(Automatic LAN Discovery)* |
| :---: | :---: |
| ![Connected Multiplayer Room](docs/screenshots/mp_connected_lobby.png) | ![Local Network LAN Multiplayer](docs/screenshots/mp_lan.png) |

- **Public Rooms *(Best for jumping into a match with anyone)*:**
  - Click **Browse & Join** to see active lobbies, or **Create Public Room** to host your own with selectable **Region** (`Auto`, `NA-West`, `NA-East`, `South America`, `EU-West`, `EU-East`, `Middle East`, `Africa`, `Asia-NE`, `Asia-SE`, `Oceania`), **Max Players** (`2–6`), and an optional password.
  - A **green unlocked padlock** means anyone can join right away; a **red locked padlock** means a password is required (clicking **Join** opens a quick inline password prompt).
  - Every Uprising Public Room is **IP Protected** by default.
- **Invite / Friends *(Best for private sessions with friends)*:**
  - Switch to **Host a Room** to generate a private **Invite Code**, click **Copy Invite**, and send it to your friends. They switch to **Join a Room**, paste the code, and click **Join Room**.
  - **Hide IP (Private Cloud Relay):** Leave this checked if you want full IP privacy (great for streams or Discord groups). Uncheck it when playing with trusted friends for a direct peer-to-peer connection and the lowest possible ping.
- **LAN *(Same Wi-Fi / House Party)*:**
  - Click **Host on LAN** and everyone on your local Wi-Fi or Ethernet sees your room automatically under **Nearby LAN Rooms** — no internet connection required.

### Together Mode in 16:9

![3v3 Light vs. Dark Match on Rail Temple in 16:9](docs/screenshots/together_match_rail_temple.jpg)

| Close-Quarters Combat & Overhead Markers | Single-Screen Pre-Match Lobby & Kit Select |
| :---: | :---: |
| ![Together Mode 3v3 Combat](docs/screenshots/together_match_combat.jpg) | ![Together Mode Lobby and Kit Select](docs/screenshots/together_lobby_kit.jpg) |

- **Live Corner Status Badge:** While playing in a room, a compact pill in the top-right corner shows player count, host status, live ping, and whether your link is `Direct` or `Relayed` (for example, `Room · 4P · 38 ms · Direct`).
- **Host Lobby Tools:** Hosts can view every player's live ping, **Kick** or **Ban** disruptive players, and click **End & Close Room** when finished — or **Back to Game** to keep the room open while playing.
- **Rebuilt 16:9 Together Mode UI & HUD:** Every Together screen — Mode Select, Gear Select, Waiting Room / Practice Range (with a **Players & Teams** shortcut in Pause), Live Matches, and Post-Match Podium / Mystery Bonus / Standings — runs cleanly on a single 16:9 screen, complete with overhead player HP & weapon markers, your selected Power name above the team bar, and a compact picked-up item slot.
- **Hideable Side Team Bars:** Press **`Tab`** on keyboard or **`D-Pad Up`** on controller during a match (rebindable in Settings) to smoothly slide the left/right team healthbars off-screen and back on whenever you want a cleaner view.
- **Built-In Fair Play:** Cheats, Save States, and Z-Target auto lock-on are automatically disabled while you're in a multiplayer room so matches stay fair, and opening the Pause or Settings menu keeps the game running in the background so you never freeze or drop out of a match.

<details>
<summary>Playing with Citra / Azahar Emulator Users & Custom Servers (Advanced)</summary>

- **Citra / Azahar Cross-Play *(Experimental)*:** Open **Multiplayer → Public Rooms** and expand **Legacy Citra / Azahar Servers (UDP ENet)** at the bottom to join an existing Citra or Azahar room by server list or `ip:port` (default port `24872`), then meet up in **Together → Nearby**. *(Note: Uprising Recompiled can join Citra/Azahar rooms, but hosting a Citra/Azahar room must be done from Citra/Azahar or a `citra-room` server; Citra/Azahar connections go directly to the room host's IP without our cloud relay.)*
- **Custom Public Room Server:** If you run your own Uprising lobby relay server, click **Custom Server...** inside the **Public Rooms** tab to point the browser at it. Most players never need to touch this.

</details>

---

## Cool Features

### Native 16:9 Widescreen, 21:9 Ultrawide, 4× HD Vector Text & Up to 16× Ultra HD
Every major screen—Title Screen, Mode Select, Solo Hub, Chapter Select, Fiend's Cauldron, Arms Altar, Gear, Weapon Fusion, and the in-battle HUD & dialogue portraits—has been rebuilt for a single widescreen display instead of cramped dual 3DS displays.
- **Native 16:9 Widescreen (default) & 21:9 Ultrawide:** True expanded 3D field of view with aspect-compensated 2D battle HUD, reticles, portraits, subtitles, and title logo so nothing stretches (`5:3 (Original 3DS)` remains selectable in **Settings → Graphics**).
- **4× Native-Vector HD Fonts (Desktop):** Lazily renders crisp `1024×1024` anti-aliased vector font sheets at 1080p/1440p/4K (while keeping user texture packs higher priority).
- **Scale up to 16× (6400×3840)** with **16× anisotropic filtering** on PC & macOS.
- **Windowed, Windowed Borderless, and Fullscreen** display modes (including native Wayland fullscreen) with smart hardware-aware first-launch presets.
- Need the classic bottom screen? Press **`F2`** (PC/macOS) or click **Right Stick (`R3`)** (controller/Switch) to toggle it anytime.

| Solo Hub | Chapter Select |
| :---: | :---: |
| ![Solo Hub](docs/screenshots/solo_hub.jpg) | ![Chapter Select](docs/screenshots/chapter_select.jpg) |

| Fiend's Cauldron | Weapon Select |
| :---: | :---: |
| ![Fiend's Cauldron](docs/screenshots/fiends_cauldron.jpg) | ![Weapon Select](docs/screenshots/weapon_select.jpg) |

### Smooth High-FPS Play (30 / 60 / 90 / 120 / 144 / 165 / 240 / Uncapped)
*Kid Icarus: Uprising* originally ran at 30 FPS on 3DS. With **Frame Interpolation** enabled, the GPU smoothly interpolates 3D motion to your monitor's refresh rate—**60, 90, 120, 144, 165, 240 FPS, or Uncapped** on desktop (and up to **60 FPS** on Switch)—while keeping game logic, physics, and audio locked at authentic 1× speed.

### Mouse + Keyboard, Twin-Stick, Gyro, Joy-Con, Wii Remote & Z-Targeting
No more hand cramps from stylus controls!
- **Mouse & Keyboard (PC / macOS):** Play like a native PC shooter with `WASD` movement, direct 1:1 mouse aiming, left-click fire, hold right-click camera view, `R` Z-target / quick-turn, `F` power activation, and bindable extra mouse buttons (`Mouse 4/5`, `Middle/Right Click`, `Scroll Up/Down`). Every action is clearly labeled and rebindable in **Settings → Controls**.
- **Simultaneous Mouse/Trackpad + Controller:** Aim seamlessly with a mouse, Steam Deck trackpad, or IR pointer alongside controller sticks, gyro, triggers, and buttons on the exact same frame—ideal for Steam Deck trackpad aiming or Wiimote + Nunchuk play.
- **Dedicated On-Foot Sprint / Dodge Button (Independent for KB+M & Controller):** Prefer not to dash accidentally by flicking the stick or double-tapping WASD? Switch **Sprint / Dodge mode** to **Hold Button** or **Toggle Button** independently in **Settings → Controls** and **Settings → Controller** (default `Shift` on KB, `L3 (Click Stick)` on controller—rebindable to any button).
- **Twin-Stick, Native HID Gyro, Joy-Con & Wii Remote Support:**
  - Plug in an **Xbox**, **DualSense**, **DualShock 4**, **Switch Pro / 8BitDo (Switch mode)**, **Switch Joy-Con (L & R)**, or play on **Steam Deck / Switch** for full right-stick camera & reticle control, direct hardware gyro aiming, auto-detected button glyphs, live stick/deadzone scopes, full controller menu navigation, and separate **Air & Land** sensitivity and aim inversion toggles.
  - **Wii Remote / Wii Remote Plus + Nunchuk (*Sin & Punishment* style):** Supports absolute pointer aiming (**Mayflash DolphinBar Mode 1/2**, `xwiimote`, Steam Input "Mouse Region", lightguns) plus native Linux `hid-wiimote` IR + MotionPlus and raw HID, with automatic docked Steam Deck IMU handoff whenever an external controller connects.
- **Zelda-Style Z-Targeting (`R` / `RB` / `R1`):** Tap on foot to snap the camera and crosshair onto nearby enemies; hold to stay locked on while circle-strafing and flick the right stick to switch targets. Press `T` / `Y` / `△` to center only the reticle, or `Middle Click` / `L3` to center both camera and reticle behind Pit.

### Built-In Mod & HD Texture Pack Manager (GameBanana + Live Hot-Reload)
Open **Settings → Mods** to install and organize RomFS mods, ExeFS/IPS/BPS patches, and Citra/Azahar HD PNG texture packs without touching any folders by hand:
- **Drag & Drop or One-Click Import:** Drop `.zip`, `.7z`, `.tar.gz`, `.ips`/`.bps`, or extracted mod folders straight onto the game window—nested archives and Luma3DS/Citra folder layouts unwrap automatically.
- **GameBanana Browser & Quick URL Importer:** Browse downloadable *Kid Icarus: Uprising* mods right from GameBanana or paste any GameBanana, GitHub Releases, or direct archive URL to download and install in one click.
- **Priority Load Order & Live Hot-Reload:** Each mod lives in its own isolated folder (`mods/<title_id>/library/`) with independent enable/disable toggles and priority arrows. Texture pack changes hot-reload live in Vulkan with clean portrait transparency (no restart needed).

### Rich Discord Presence & Runtime ROM Icons
- **Rich Discord Presence (Desktop):** Enable in **Settings → Audio & Window** to display live Solo chapter titles (all 25 chapters), active battle phases (*Air Battle*, *Land Battle*, *Vehicle*, *Paused*), and menu hubs (*Fiend's Cauldron*, *Weapon Fusion*, *Chapter Select*, etc.) with native, Flatpak, and Snap Discord support plus a clickable GitHub link.
- **Clean-Room Icons & Runtime ROM Icon:** Ships with clean-room wing icons and automatically composes a crisp 256×256 Pit-on-Angel-Land window/taskbar icon at runtime from your own ROM (including automatic Linux Wayland dock integration).

### Portable Mode, 3DS Saves & One-Click Updates
- **Portable / Local Storage Mode (Desktop):** Keep everything (ROM, saves, caches, logs, and settings) in a single portable folder with zero AppData writes—toggleable on first launch, via **Settings → System → Storage** (with safe background migration and optional AppData cleanup), or via `portable.txt` / `--portable`.
- **3DS Save Import & Export:** Decrypted 3DS saves (`00.SAV`, `01.SAV`, etc.) from **Checkpoint**, **JKSM**, **Citra**, and **Azahar** work directly on all platforms—with automatic backups before overwriting anything.
  - **PC / macOS / Steam Deck:** Open **Settings → System → Save Data** (`Import Save Files`, `Import Save Folder`, or `Export Save`).
  - **Nintendo Switch:** Drop `.SAV` files (or a Checkpoint folder) into `sdmc:/switch/uprisingnx/save/import/` or manage them in **Settings → Save & System**.
- **Built-In Auto-Updater:** Checks GitHub Releases automatically and installs new versions with one click right from **Settings → System → Updates** (desktop) or **Settings → Save & System** (Switch)—including an optional snapshot/pre-release toggle for early builds.

### Smart Switch Handheld & Docked Presets
On Nintendo Switch, Handheld and Docked settings are stored separately and switch automatically the instant you dock or undock—defaulting to smooth interpolated play out of the box, with a crisp locked-30 `Quality` mode and full `Custom` tuning available anytime.

---

## Controls Quick Reference

### PC, macOS & Steam Deck

![Default PC and macOS Keyboard, Mouse, and Gamepad Controls](docs/controls-pc.svg)

| Action | Keyboard + Mouse | Gamepad (`Xbox` / `PlayStation` / `Nintendo`) |
| --- | --- | --- |
| **Move / Dash** | `W` `A` `S` `D` *(double-tap, or optional Hold/Toggle `Shift`)* | Left Stick *(flick, or optional Hold/Toggle `L3 Click`)* |
| **Aim / Camera** | Mouse / Trackpad / Wiimote IR *(direct 1:1 aim)* | Right Stick + Native HID Gyro / Joy-Con / Wiimote |
| **Fire / Melee** | `Left Click` *(or `Space`)* | `LB`/`L1`/`L`, `LT`/`L2`/`ZL`, or `RT`/`R2`/`ZR` |
| **Z-Target / Level Camera** | `R` *(Z-target / quick turn)* · `Middle Click` *(level behind Pit)* | `RB` / `R1` / `R` *(Z-target)* · `L3 (Click)` *(level behind Pit)* |
| **Change Camera View** | `Hold Right Click` *(or `C`)* | D-Pad Up |
| **Center Reticle** | `T` | `Y` / `△` / `X` |
| **Activate Power** | `F` | D-Pad Down |
| **Cycle Powers** | `Q` `E` / `Mouse Wheel` | D-Pad Left / Right |
| **Toggle Match Team Bars** | `Tab` *(Together matches, rebindable)* | D-Pad Up *(Together matches, rebindable)* |
| **Toggle Bottom Screen** | `F2` *(rebindable)* | `R3 (Click)` |
| **Skip Cutscenes / 3DS Start** | `P` | `Start` / `Options` / `+` |
| **App Pause & Settings** | `Esc` | `View` / `Create` / `Minus` (`-`) or `Home` *(full pad nav)* |
| **Window / Mouse Hotkeys** | `F11` *(Fullscreen)* · `F1` *(Toggle mouse capture)* | — |

### Nintendo Switch

![Default Nintendo Switch Controls](docs/controls.svg)

| Input | Action |
| --- | --- |
| **Left / Right Stick + Gyro** | Move & native aiming / camera control |
| **L / ZL / ZR** | Fire / Melee |
| **R** | Quick Turn / Z-Target + center reticle on foot *(tap to snap, hold to lock, flick Right Stick to switch)* / recenter reticle in air |
| **Y** | Center reticle only on foot *(pauses gyro while held)* / recenter reticle in air |
| **Left Stick Click (`L3`)** | Center camera & reticle behind Pit |
| **Right Stick Click (`R3`)** | Toggle bottom screen overlay |
| **`Minus` (`-`)** | Open / close tabbed Settings menu (`L` / `R` switches tabs) |
| **`Plus` (`+`)** | 3DS `Start` *(Pause / Skip Cutscenes)* |
| **Hold `R3` + D-Pad** | Left: Cycle Preset · Up/Down: Resolution (`1x`–`4x`) · Right: Toggle Smooth Mode |
| **`Plus` + `Minus`** | Quit immediately |

<details>
<summary>Switch Handheld & Docked Presets (settings.ini)</summary>

| Preset | Mode | Resolution | Smooth Mode | Target |
| --- | --- | --- | --- | --- |
| **`performance`** *(default)* | Handheld | Battles `1x` (240p) · Menus `2x` (480p) | **On** | Up to **60 fps** (interpolated) |
| **`performance`** *(default)* | Docked | Battles `3x` (720p) · Menus `4x` (960p) | **On** | Up to **60 fps** (interpolated) |
| **`quality`** | Handheld | `2x` (480p) everywhere | Off | Locked **30 fps** |
| **`quality`** | Docked | `4x` (960p) everywhere | Off | Locked **30 fps** |
| **`custom`** | Handheld / Docked | User-defined `1x`–`4x` (`battle_scale`, `menu_scale`) | User-defined | Custom |

</details>

---

## Frequently Asked Questions (FAQ)

- **What is Kid Icarus: Uprising Recompiled?**
  **Kid Icarus: Uprising Recompiled** (developed at `Angle-Brackets/UprisingRecompiled`, originally launched on Switch as *UprisingNX*) is a standalone ahead-of-time (AOT) static recompilation and Vulkan port of the 2012 Nintendo 3DS game *Kid Icarus: Uprising*. Rather than running as a traditional 3DS emulator, it compiles your legally dumped copy into native x86-64 or ARM64 machine code on first launch and adapts the dual-screen UI into a unified 16:9 / 21:9 experience with native mouse, twin-stick, and gyro controls.
- **What is the easiest way to install Kid Icarus: Uprising Recompiled?**
  Install and auto-update with one click via **RecompLauncher** (Easy Setup) or **Quiver**, or download the standalone archive for Windows, macOS (Apple Silicon), Linux / Steam Deck, or Nintendo Switch directly from [GitHub Releases](https://github.com/Angle-Brackets/UprisingRecompiled/releases/latest). On Nintendo Switch, launch Homebrew Menu via **Title Override** (hold `R` while opening a game), as Album (Applet) mode lacks the required memory and JIT permissions.
- **Which platforms and GPUs are supported?**
  **Windows** (10/11 64-bit), **macOS** (Apple Silicon, macOS 13+), **Linux & Steam Deck / SteamOS** (x86-64), **Nintendo Switch** (homebrew `.nro`), and **Android** (Beta APK in [Discussion #37](https://github.com/Angle-Brackets/UprisingRecompiled/discussions/37)). Windows and Linux require a **Vulkan 1.3**-capable GPU driver (with an OpenGL fallback); macOS Apple Silicon bundles MoltenVK over Metal 3 automatically.
- **Which ROM regions and file formats work?**
  Decrypted **USA** (`0004000000030100`), **European** (`0004000000030200`, Multi-5), and **Japanese** (`0004000000030000`) dumps in `.3ds`, `.cci`, `.zcci`, `.cia`, or `.cxi` format. On USA/EUR ROMs, you can also import Japanese voices (from a decrypted Japanese ROM, Undub ROM, or LayerFS voice pack) in **Settings → Audio & Window** and switch between English and Japanese audio anytime.
- **Does it support mouse & keyboard, controllers, gyro, and Steam Deck?**
  Yes. It supports full mouse & keyboard aiming (with multi-key combo bindings), twin-stick gamepads, and native SDL3/HID/DSU gyro for **DualSense, DualShock 4, Switch Pro, Joy-Con (L+R), Nintendo Switch 2 USB controllers, Wii Remote + Nunchuk, and Steam Deck**.
- **Can I import my 3DS / Citra / Azahar saves and install mods?**
  Yes. Import or export decrypted `00.SAV` / `01.SAV` files directly in **Settings → System** (saves with custom 3DS control presets work automatically without breaking fire or power bindings), and install HD texture packs, RomFS mods, or voice packs via the built-in **GameBanana Mod Manager**.
- **Does it have Online Multiplayer?**
  Yes! **Together Mode** (**Light vs. Dark** and **Free-for-All**, up to 6 players) works online and over LAN across **Windows, macOS, Linux / Steam Deck, and Android** — including **USA ↔ EUR** cross-region play — with IP-protected Public Rooms, private Invite Codes, automatic LAN discovery, and experimental joining of legacy Citra / Azahar rooms. See [Online & Local Multiplayer (Together Mode)](#online--local-multiplayer-together-mode) above for the 2-step guide.
- **What are the current limitations?**
  Online multiplayer is not yet available on Nintendo Switch (offline/local only for now), **Pretendo Online** (for playing with real 3DS consoles) and **StreetPass** are not implemented yet, and seeing a new visual effect for the very first time may briefly hitch once while its shader compiles and caches to disk.

---

## Technical Architecture & Building From Source

<details>
<summary>Architecture Overview, Design Decisions & Repository Layout</summary>

The project is built around a shared multi-platform core: a **dual-architecture self-bootstrapping AOT compiler (`x86-64` & `AArch64`)**, a **3DS kernel & HLE runtime**, a **shared KIU crate (`kiu-common`)** housing 16:9/21:9 layouts, aiming, regional hints, and **Native 60 FPS** AOT overrides, a **PICA200 → Vulkan 1.3 renderer** with an async present thread, and thin platform frontends for **Desktop**, **Android**, and **Nintendo Switch**.

```mermaid
flowchart LR
    classDef aot fill:#b45309,stroke:#f59e0b,stroke-width:2px,color:#ffffff
    classDef core fill:#1d4ed8,stroke:#60a5fa,stroke-width:2px,color:#ffffff
    classDef gpu fill:#6d28d9,stroke:#a78bfa,stroke-width:2px,color:#ffffff
    classDef fe fill:#0f766e,stroke:#2dd4bf,stroke-width:2px,color:#ffffff

    ROM["Decrypted USA / EUR / JPN ROM\n(.cia / .3ds / .cci / .zcci / .cxi)"]:::aot --> AOT["zakuro-aot\nARMv6K/Thumb/VFPv2 ->\nx86-64 or AArch64 (runs once)"]:::aot

    AOT --> Cache["Arch-Keyed AOT Cache\n(aot_v11_<arch>_*.aot / .bin)"]:::aot
    Cache -->|"VirtualAlloc / mmap /\nMAP_JIT / CodeMemory"| Core["zakuro-core\n3DS Kernel · HLE Services\n4x HD Shared Font · GPU Thread"]:::core

    Kiu["kiu-common\n16:9/21:9 Layouts · Aiming · Z-Target\nRegional Hints · aot_overrides.rs\n(Native 60 FPS + Engine Guards)"]:::core <--> Core
    Kiu -.->|"Hints & Overrides"| AOT

    Core --> GPU["zakuro-gpu\nPICA200 -> Vulkan 1.3 / GL 3.3\nCranelift Shader JIT · TwinTape Replay\nFMV Upscaler · HD Texture Slabs"]:::gpu
    GPU --> Present["zakuro-present\nAsync Vulkan Present Thread\n& CPU Screen Read Cache"]:::gpu

    Present --> VkPC["Desktop Vulkan 1.3 / GL 3.3\n& MoltenVK 1.4 (macOS Metal)"]:::gpu
    Present --> VkDroid["Android Vulkan 1.3\n& libadrenotools (Turnip)"]:::gpu
    GPU --> VkNX["Switch mesa-switch (NVK)\nVK_NN_vi_surface"]:::gpu

    FePC["Desktop Frontend (platforms/pc)\nwinit · egui · SDL3 · hidapi/DSU · cpal"]:::fe <--> Core
    FePC <--> Kiu
    FePC --> VkPC

    FeDroid["Android Frontend (platforms/android)\nGameActivity · Multi-Touch · Dual-Screen\nOboe · SAF Saves"]:::fe <--> Core
    FeDroid <--> Kiu
    FeDroid --> VkDroid

    FeNX["Switch Frontend (platforms/nx)\nlibnx · WSOLA audren · OTA Updater"]:::fe <--> Core
    FeNX <--> Kiu
    FeNX --> VkNX
```

- **Self-bootstrapping dual-arch AOT (`zakuro-aot`):** Lowers the full ARMv6K + Thumb-1 + VFPv2 game binary directly into position-independent `x86-64` or `AArch64` machine code on first launch using regional function hint tables (`hints_kiu_{usa,eur,jpn}.bin`), 1.0× single-owner deduplication (`~87–92 MiB` on AArch64, fitting inside a single Horizon `CodeMemory` slot), literal-pool folding, host `MXCSR`/`FPCR` isolation, and 256,000+ differential ISA fuzz tests verified on both `x86-64` and real Apple Silicon `MAP_JIT` in CI.
- **Native 60 FPS, engine guards & gameplay hooks (`kiu-common/src/aot_overrides.rs`):** Shared across PC, Android, and Switch, native AOT overrides bypass the 3DS resistive touchscreen spring-damper for raw 1:1 mouse/stick/gyro/Z-target aiming, power Darkshade's **Native 60 FPS** timing/audio/gameplay parity fixes and vanilla crash guards across USA/EUR/JPN ROMs, and drive the unified 16:9 / 21:9 UI layouts without patching the ROM on disk.
- **PICA200 → Vulkan 1.3, Async Present & Arbitrary-`t` Replay (`zakuro-gpu`):** Translates PICA200 TEV combiners & raster state to Vulkan 1.3 (`dynamic_rendering`, `synchronization2`, with an OpenGL 3.3 desktop fallback) across Desktop Vulkan, MoltenVK (Metal), Android Vulkan / `libadrenotools` Turnip, and `mesa-switch` (NVK). Includes a multi-threaded Cranelift vertex shader JIT, persistent disk pipeline caches (`.bin` + `.keys`/`.keystr`) with async background compilation, a dedicated `zakuro-present` async presentation thread (on Desktop & Android), GPU compute depth downscaling, runtime edge-directed FMV upscaling, HD texture slab streaming, and a double-buffered device-local `TwinTape` replay engine for arbitrary-`t` high-FPS 3D interpolation (`30`–`240+` FPS).
- **Platform Frontends, Input & Audio:** Desktop uses `winit` + `egui` + **SDL3** (`gilrs` fallback) + `hidapi`/DSU IMU threads + `cpal` + macOS Game Mode/QoS; Android uses Kotlin `GameActivity` (`UprisingActivity.kt`) + `winit`/`egui` + multi-touch HUD + `Presentation` dual-screen output + `libadrenotools` Turnip loading + Oboe (`cpal`); Switch uses `libnx` + a dedicated **WSOLA** time-stretching `audren` audio thread and hardware-in-the-loop testing via [Kickstand](https://github.com/Angle-Brackets/kickstand) (excluded from releases via `KICKSTAND=0`).

| Path | Role |
| --- | --- |
| `platforms/pc/` | Desktop entry point (`uprising-recompiled`), Windows icon/subsystem, macOS bundle & Hardened Runtime entitlements |
| `platforms/android/app/` & `platforms/android/rust/` | Android Kotlin `GameActivity` (`UprisingActivity.kt`), Gradle APK packaging, JNI bridge, dual-screen `Presentation`, SAF save picker, and `libadrenotools` loader |
| `platforms/nx/rust/` & `platforms/nx/c/` | Switch frontend staticlib, `libnx` C shell, `CodeMemory` allocator, WSOLA `audren` audio, OTA updater |
| `crates/kiu-common/` | Shared 16:9/21:9 UI layouts, state detection, aiming math, regional AOT hints (`usa`/`eur`/`jpn`), and `aot_overrides.rs` (Native 60 FPS + engine guards) |
| `zakuro/crates/zakuro/` | Shared Desktop & Android shell (`winit` + `egui` parchment UI, SDL3/`gilrs`, `hidapi`/DSU gyro, `cpal`/Oboe, async presenter, macOS Game Mode, saves, auto-updater) |
| `zakuro/crates/zakuro-aot/` | Dual-arch ARMv6K/Thumb/VFPv2 → `x86-64` & `AArch64` AOT compiler (`FORMAT_VERSION = 11`) and differential fuzz suite |
| `zakuro/crates/zakuro-core/` | 3DS kernel, dedicated GPU worker thread, HLE services (`nwm::UDS`, `ac:u`, `soc:U`, 4× HD shared font), memory bus, and RomFS/mod loader |
| `zakuro/crates/zakuro-gpu/` | PICA200 → Vulkan 1.3 / GL 3.3 renderer, Cranelift vertex shader JIT, `TwinTape` arbitrary-`t` interpolation, FMV upscaler, and HD texture slab streamer |
| `zakuro/crates/zakuro-fs/` | `.cia` / `.3ds` / `.cci` / `.zcci` / `.cxi` ROM parser and encryption/truncation validator |

</details>

<details>
<summary>Unified Multiplayer & Networking Architecture</summary>

All online and local multiplayer modes share a single **3DS 802.11 local wireless (`nwm::UDS`)** pipeline bridged to a pluggable **`RoomBackend` / `Link`** layer. The game never knows whether packets travel over Cloudflare WebSockets, Iroh QUIC P2P, local LAN TCP, or legacy Citra/Azahar ENet — every transport delivers the same virtual-MAC `802.11` UDS envelopes.

```mermaid
flowchart LR
    classDef game fill:#b45309,stroke:#f59e0b,stroke-width:2px,color:#ffffff
    classDef core fill:#1d4ed8,stroke:#60a5fa,stroke-width:2px,color:#ffffff
    classDef transport fill:#6d28d9,stroke:#a78bfa,stroke-width:2px,color:#ffffff
    classDef remote fill:#0f766e,stroke:#2dd4bf,stroke-width:2px,color:#ffffff
    classDef ui fill:#334155,stroke:#94a3b8,stroke-width:2px,color:#ffffff

    KIU["KIU Together Mode\n(Nearby: 3v3 LvD / FFA)"]:::game --> UDS["nwm::UDS HLE\n(uds.rs + uds_frame.rs)\n802.11 Beacons · EAPoL · NodeMap\nUSA <-> EUR <-> JPN comm_id Bridge"]:::core

    UDS <-->|"Virtual MAC +\n[type, ch, body]"| Link["Pluggable Room Link\n(room.rs: RoomBackend)\nFair-Play Guard · Live Ping"]:::core

    UI["Multiplayer Overlay\n(kiu_multiplayer.rs)\nRoom Browser · Invites\nKick/Ban · Status Pill"]:::ui <--> Link

    Link <--> WS["Public Rooms\n(ws_room.rs)\nBatched Binary WSS"]:::transport
    Link <--> P2P["Invite / Friends\n(p2p.rs)\nIroh QUIC Datagrams + Streams"]:::transport
    Link <--> LAN["LAN Room\n(room.rs + lan_discovery.rs)\nTCP :24873 + UDP Beacons"]:::transport
    Link <--> Citra["Legacy Citra / Azahar\n(citra_room.rs + lobby_directory.rs)\nUDP ENet v4 :24872 (Join)"]:::transport

    WS <--> CF["Cloudflare Workers + DO\n(services/public-lobby-worker)\nDirectoryDO + Hibernating RoomDO\nIP-Protected Relay"]:::remote
    P2P <-->|"Direct Hole-Punch\nor Hide-IP Relay"| IrohPeers["Other Uprising Clients\n(Win · macOS · Linux · Android)"]:::remote
    LAN <--> LanPeers["Same-Wi-Fi Clients\n(Auto LAN Discovery)"]:::remote
    Citra <--> EmuPeers["Citra / Azahar Rooms\n(Direct IP ENet Host)"]:::remote
```

- **Authentic 802.11 UDS Framing & Cross-Region Play (`uds.rs` & `uds_frame.rs`):** Implements standard 3DS `nwm::UDS` management/data frames (beacons, auth/assoc, EAPoL Start/Logoff, `NodeMap`, and `802.2` LLC/SNAP `0x876D`/`0x888E` matching Azahar's `nwm_uds`), while transparently bridging **USA (`0x00030110`) ↔ EUR (`0x00030210`) ↔ JPN (`0x00030010`)** `wlan_comm_id` values so regions discover and join each other seamlessly.
- **IP-Protected Public Rooms (`ws_room.rs` & `services/public-lobby-worker/`):** Runs on **Cloudflare Workers + Durable Objects** (`DirectoryDO` global lobby index + per-room `RoomDO` with **WebSocket Hibernation**, password salting/hashing, per-IP rate limiting, and batched binary UDS frames). Neither hosts nor players ever see each other's IP address.
- **Zero-Port-Forwarding P2P (`p2p.rs`):** Uses encrypted **Iroh QUIC** — gameplay frames ride over **unreliable QUIC datagrams** (eliminating head-of-line blocking) while join/control/member events use reliable streams. Supports **Direct Hole-Punched P2P** for lowest ping or **Hide IP (`RelayOnly`)** through private cloud relays, with live `Direct` vs. `Relayed` path reporting.
- **LAN & Legacy Emulator Interop (`room.rs`, `lan_discovery.rs`, `citra_room.rs`):** Local Wi-Fi rooms run direct TCP (`:24873`) with zero-config UDP broadcast discovery; legacy Citra/Azahar joining speaks UDP ENet (`network_version = 4`) using the exact same `uds_frame` packets.
- **Fair Play & Session Isolation:** Connecting to any room automatically disables Cheats, Save States, and Z-Target auto lock-on, keeps the emulation running while the Pause/Settings overlay is open so players never time out, and overrides the save-file name with your saved Multiplayer nickname.

| Path | Role |
| --- | --- |
| `zakuro/crates/zakuro-core/src/services/uds.rs` & `uds_frame.rs` | `nwm::UDS` HLE service, 802.11/EAPoL framing, and USA ↔ EUR ↔ JPN `wlan_comm_id` bridging |
| `zakuro/crates/zakuro-core/src/room.rs` | Pluggable `RoomBackend` / `Link` abstraction, virtual MAC router, and LAN TCP room host/client |
| `zakuro/crates/zakuro/src/p2p.rs` | Iroh QUIC P2P host/client, QUIC datagram gameplay path, hole-punching, and Hide-IP relay mode |
| `zakuro/crates/zakuro/src/ws_room.rs` | Batched binary WebSocket room client & Public Rooms API client |
| `zakuro/crates/zakuro/src/lan_discovery.rs` | Automatic UDP LAN room advertiser & browser |
| `zakuro/crates/zakuro/src/citra_room.rs` & `lobby_directory.rs` | Experimental UDP ENet v4 Citra/Azahar room client & legacy directory fetcher |
| `zakuro/crates/zakuro/src/kiu_multiplayer.rs` | Parchment Multiplayer overlay UI, host kick/ban controls, and live corner ping/path badge |
| `services/public-lobby-worker/` | Cloudflare Worker + Durable Objects (`DirectoryDO`, `RoomDO`) IP-protected public lobby & relay |

</details>

<details>
<summary>Building From Source (Windows, macOS, Linux & Switch)</summary>

### PC (Linux & Windows)

Requires **Rust 1.95+**. On Linux, also install `pkg-config`, `libasound2-dev`, `libudev-dev`, and `libclang-dev`.

```bash
# Linux
./scripts/pc/build-pc.sh

# Windows (PowerShell)
cargo build --release -p uprising-recompiled
```

### macOS (Apple Silicon)

Requires **Rust 1.95+** and **MoltenVK >= 1.3.0** (`brew install molten-vk`).

```bash
./scripts/pc/build-macos.sh --arch arm64
```

Produces `build/pc/Kid Icarus Uprising Recompiled.app` and `build/pc/uprising-recompiled-macos-arm64.dmg` with bundled `libMoltenVK.dylib`, `AppIcon.icns`, and Hardened Runtime entitlements.

### Nintendo Switch (`UprisingNX`)

Requires **devkitPro** (`devkitA64` + `libnx` + Switch portlibs) and **Rust nightly** (patched Horizon `std` is prepared automatically via `scripts/nx/horizon-std-setup.sh`).

```bash
# 1. Build the Rust Switch library
(cd platforms/nx/rust && ../../../scripts/nx/cargo-nx.sh build --release)

# 2. Link the standalone NRO (KICKSTAND=0 strips dev tooling)
make -C platforms/nx/c KICKSTAND=0 -j$(nproc)
```

> **Maintainers:** Use `./scripts/release/release.sh` to build and publish a tagged release (CI automatically attaches verified Windows, Linux, and notarized macOS desktop builds).

</details>

---

## Contributing

Bug reports, testing feedback, and pull requests are welcome!

- **Reporting Bugs:** Please include **screenshots** (or a short clip) showing the issue, along with your platform (Windows / macOS / Linux / Steam Deck / Switch), app version, GPU/device, and steps to reproduce. Attaching your `zakuro.log` (from the data folder) or `sdmc:/switch/uprisingnx/crash.txt` on Switch is also super helpful for crashes or performance issues.
- **Submitting Code Changes:** Please make sure your changes **compile cleanly for your target platform** and pass relevant tests (`cargo test`) before opening a pull request. Never commit copyrighted ROM files, keys, or game assets.

---

## Disclaimer & Legal

This project is an independent, clean-room reimplementation and ahead-of-time recompilation toolchain. It contains **no Nintendo 3DS system files, cryptographic keys, game binaries, or copyrighted assets**. Users must supply their own legally dumped, decrypted copy of *Kid Icarus: Uprising*. *Kid Icarus: Uprising* and *Nintendo 3DS* / *Nintendo Switch* are trademarks of Nintendo Co., Ltd.

---

## AI Disclosure

This project was developed with the help of AI tools. Pull requests that use AI assistance are welcome as long as they follow our [AI Policy](AI_POLICY.md).

---

## Credits

- **Logo:** [@suirenrose](https://x.com/suirenrose) on Twitter / X
- **Native 60 FPS Patch, Timing/Crash Fixes & Engine Research:** **Darkshade** — for the Kid Icarus: Uprising native 60 FPS engine patch and reverse-engineering handoff, including:
  - Core vblank-unit 60 FPS engine timing, dynamic 30 ↔ 60 FPS scheduler queue conservation, real-time stage-entry 60 FPS policy, one-way platform lip fix, and script fade completion
  - 60 FPS gameplay & audio parity fixes: 3D projectile/listener Doppler pitch & velocity-cap compensation, passive/ground item & Daybreak collision cadence, weapon reload/fire-interval boundary quantization, enemy firing cadence/overshoot handling, and item timeout/lifetime repairs
  - Vanilla engine stability fixes: null-actor component guard, post-match idol award & intrusive-list crash guards, full resource arena guard, and failed resource pool-init leak fix
  - Regional (USA / EUR / JPN) function address reference and gyro aiming insights (Local vs. Global / World-space gyro)

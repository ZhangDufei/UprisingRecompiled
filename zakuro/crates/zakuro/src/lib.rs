//! Zakuro's frontend, a window showing the library of games or a game with
//! a menu over it, and the loop that drives the emulated console one frame
//! at a time.

#[cfg(not(target_os = "horizon"))]
mod achievements;
pub mod android_bridge;
mod audio;
mod camera;
mod citra_room;
mod cli;
mod discord;
mod gamepad;
mod gui;
mod gyro;
mod gyro_pointer;
mod hud_preview;
mod hud_rom_assets;
mod icon_upscale;
mod input;
mod kiu_multiplayer;
mod kiu_options;
mod lan_discovery;
mod library;
mod lobby_directory;
mod menu_icons;
mod menus;
pub mod mod_manager;
mod p2p;
mod ws_room;
mod pad_nav;
mod prompts;
mod present;
#[cfg(not(target_os = "horizon"))]
mod recomp_ach;
mod recompile;
mod report;
mod saves;
mod screen_awake;
#[cfg(not(target_os = "android"))]
mod sdl_pad;
mod settings;
mod storage;
mod touch_overlay;
pub mod ui_sfx;
mod updater;
pub mod rom_check;
pub mod voice_pack;
mod warm;
#[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
mod window_system;
mod zig;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, KeyEvent, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

use zakuro_common::Screen;
use zakuro_core::services::hid::PadState;
use zakuro_core::{loader, Config, FrameOutcome, System};
use zakuro_gpu::{layout, GpuScreen, Overlay, PresentError, RendererKind, ScreenImage, Viewport};

use gui::Gui;
use input::{AimMode, Keyboard};
use library::Library;
use menus::{Action, Menus};
use present::Backend;
use recompile::{Job, Stage, Toolchain};
use settings::{
    CameraSource, FpsLimit, InputAtom, Keys, MouseBind, PadButtons, Renderer, Screens, Settings, TouchOverlayMode,
    VoiceLanguage, WindowMode,
};

pub use zakuro_core::recompiled::Linked;

/// runs the emulator as the command line says, on recompiled code linked
/// into the program when there is some.
pub fn run(linked: Option<Linked>) {
    run_with_mode(linked, false, None);
}

/// runs Kid Icarus: Uprising Recompiled directly on PC with built-in AOT
/// compilation/caching and a KIU-first setup flow.
pub fn run_kiu() {
    run_with_mode(None, true, None);
}

/// Returns `true` when the primary monitor's physical aspect ratio is ~16:10 (e.g. Steam Deck
/// or 16:10 laptops), within `[1.54, 1.64]`.
fn prefer_wide16x10(width: u32, height: u32) -> bool {
    height > 0 && (1.54..=1.64).contains(&(f64::from(width) / f64::from(height)))
}

/// Guards `winit::monitor::MonitorHandle::size()` against `winit` Windows panics when
/// `GetMonitorInfoW` transiently fails (e.g. Wine, RDP, or monitor wake/hotplug).
fn safe_monitor_size(m: &winit::monitor::MonitorHandle) -> Option<winit::dpi::PhysicalSize<u32>> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| m.size())).ok()
}

/// Guards `winit::monitor::MonitorHandle::refresh_rate_millihertz()` against transient
/// Windows monitor-info panics.
fn safe_monitor_refresh_mhz(m: &winit::monitor::MonitorHandle) -> Option<u32> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| m.refresh_rate_millihertz()))
        .ok()
        .flatten()
}

/// runs Kid Icarus: Uprising Recompiled with an embedded window icon (PNG/JPG/ICO bytes).
pub fn run_kiu_with_icon(window_icon: Option<&'static [u8]>) {
    run_with_mode(None, true, window_icon);
}

/// Runs Kid Icarus: Uprising Recompiled on Android using `GameActivity`.
#[cfg(target_os = "android")]
fn android_thread_role(role: &str, _index: usize) {
    if role == "compiler" {
        // Lower background shader compiler thread priority so pipeline compilation
        // does not starve the CPU/GPU emulation or shading threads on big.LITTLE SoCs.
        unsafe extern "C" {
            fn setpriority(which: i32, who: u32, prio: i32) -> i32;
        }
        const PRIO_PROCESS: i32 = 0;
        unsafe {
            setpriority(PRIO_PROCESS, 0, 6);
        }
    }
}

#[cfg(target_os = "android")]
pub fn run_android(app: winit::platform::android::activity::AndroidApp) {
    use winit::platform::android::EventLoopBuilderExtAndroid;

    let _ = zakuro_gpu::THREAD_ROLE.set(android_thread_role);
    report::init();
    if let Some(prop) = android_bridge::system_property("debug.zakuro.force_vk11") {
        if matches!(prop.trim(), "1" | "true" | "yes" | "TRUE") {
            zakuro_gpu::set_force_vk11_fallback(true);
        }
    }
    if android_bridge::data_dir().is_none() {
        if let Some(dir) = app.external_data_path().or_else(|| app.internal_data_path()) {
            android_bridge::set_data_dir(dir);
        }
    }
    let options = cli::Options::default();
    let mut state = init_app(None, true, None, options);
    state.audio = audio::Audio::open(zakuro_core::AUDIO_SAMPLE_RATE)
        .inspect_err(|error| log::warn!("no sound, {error}"))
        .ok();
    state.apply_volume();
    if let Some(audio) = &state.audio {
        log::info!(
            "audio: opened at {} Hz (mute={}, volume={:.0}%, voice={:.0}%)",
            audio.output_rate(),
            state.settings.mute,
            state.settings.volume * 100.0,
            state.settings.voice_volume * 100.0,
        );
    }

    let mut builder = EventLoop::builder();
    builder.with_android_app(app);
    let event_loop = builder.build().expect("create Android event loop");
    event_loop.set_control_flow(ControlFlow::Poll);
    if let Err(error) = event_loop.run_app(&mut state) {
        log::error!("zakuro android event loop exited with error: {error}");
    }
    // Ensure emulation state, saves, audio, and Vulkan pipeline cache are flushed before
    // asking the Activity to finish and terminating the process (avoids winit's one-EventLoop-
    // per-process `RecreationAttempt` panic if Android later reuses a cached process).
    drop(state);
    android_bridge::finish_and_exit();
}

/// RAII guard enabling 1 ms Windows system timer resolution (`timeBeginPeriod(1)`)
/// so high-FPS frame pacing (90/120/144/165/240 FPS) does not oversleep in 15.6 ms ticks.
#[cfg(windows)]
struct HighResTimerGuard(bool);

#[cfg(windows)]
fn windows_thread_role(role: &str, _index: usize) {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThread() -> isize;
        fn SetThreadPriority(h_thread: isize, n_priority: i32) -> i32;
    }
    // Promote GPU/shader/shade workers above normal while keeping background PSO warmup
    // below normal so shader compilation never steals P-core slices from 60 Hz emulation.
    let prio = match role {
        "gpu" | "shader" | "shade" => 1, // THREAD_PRIORITY_ABOVE_NORMAL
        _ => -1,                         // THREAD_PRIORITY_BELOW_NORMAL
    };
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), prio);
    }
}

#[cfg(windows)]
impl HighResTimerGuard {
    fn acquire() -> Self {
        #[link(name = "winmm")]
        extern "system" {
            fn timeBeginPeriod(u_period: u32) -> u32;
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentProcess() -> *mut u8;
            fn SetPriorityClass(h_process: *mut u8, dw_priority_class: u32) -> i32;
        }
        // ABOVE_NORMAL_PRIORITY_CLASS keeps emulation/GPU threads on P-cores on Intel
        // hybrid CPUs and prevents 500 ms background telemetry services from stalling frames.
        const ABOVE_NORMAL_PRIORITY_CLASS: u32 = 0x0000_8000;
        unsafe {
            let _ = SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS);
        }
        let _ = zakuro_gpu::THREAD_ROLE.set(windows_thread_role);
        // TIMERR_NOERROR == 0
        let ok = unsafe { timeBeginPeriod(1) } == 0;
        Self(ok)
    }
}

#[cfg(windows)]
impl Drop for HighResTimerGuard {
    fn drop(&mut self) {
        if self.0 {
            #[link(name = "winmm")]
            extern "system" {
                fn timeEndPeriod(u_period: u32) -> u32;
            }
            unsafe {
                timeEndPeriod(1);
            }
        }
    }
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MACOS_QOS_USER_INTERACTIVE: u32 = 0x21;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MACOS_QOS_USER_INITIATED: u32 = 0x19;

/// Maps Zakuro worker roles onto macOS Darwin QoS classes so emulation, GPU, and
/// shader JIT threads stay on Performance cores while background PSO warmup yields gently.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn macos_qos_for_role(role: &str) -> u32 {
    match role {
        "gpu" | "shader" | "shade" => MACOS_QOS_USER_INTERACTIVE,
        _ => MACOS_QOS_USER_INITIATED,
    }
}

#[cfg(target_os = "macos")]
fn macos_set_current_thread_qos(qos: u32) {
    extern "C" {
        fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: std::ffi::c_int) -> std::ffi::c_int;
    }
    // SAFETY: `pthread_set_qos_class_self_np` only adjusts the calling thread's scheduling class.
    unsafe {
        let _ = pthread_set_qos_class_self_np(qos, 0);
    }
}

#[cfg(target_os = "macos")]
fn macos_thread_role(role: &str, _index: usize) {
    macos_set_current_thread_qos(macos_qos_for_role(role));
}

#[cfg(target_os = "macos")]
pub(crate) mod macos_objc {
    use std::ffi::{CStr, c_char, c_void};

    #[link(name = "Foundation", kind = "framework")]
    extern "C" {}

    #[link(name = "objc")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
        fn objc_autoreleasePoolPush() -> *mut c_void;
        fn objc_autoreleasePoolPop(pool: *mut c_void);
    }

    /// RAII wrapper around `NSProcessInfo`'s `beginActivityWithOptions:reason:`
    /// / `endActivity:` assertion.
    pub(crate) struct ActivityGuard {
        process_info: *mut c_void,
        activity: *mut c_void,
    }

    impl ActivityGuard {
        pub(crate) fn acquire(options: u64, reason: &CStr) -> Option<Self> {
            type MsgSend0 = unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void;
            type MsgSend1Ptr = unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_char) -> *mut c_void;
            type MsgSendU64Ptr = unsafe extern "C" fn(*mut c_void, *mut c_void, u64, *mut c_void) -> *mut c_void;

            // SAFETY: All Objective-C runtime lookups and non-variadic `objc_msgSend` casts follow
            // Apple's Foundation ABI inside an explicit autorelease pool.
            unsafe {
                let pool = objc_autoreleasePoolPush();
                let mut process_info = std::ptr::null_mut();
                let mut activity = std::ptr::null_mut();

                let ns_process_info_cls = objc_getClass(c"NSProcessInfo".as_ptr());
                let ns_string_cls = objc_getClass(c"NSString".as_ptr());
                if !ns_process_info_cls.is_null() && !ns_string_cls.is_null() {
                    let msg_send = objc_msgSend as *const c_void;
                    let send0: MsgSend0 = std::mem::transmute(msg_send);
                    let send_cstr: MsgSend1Ptr = std::mem::transmute(msg_send);
                    let send_begin: MsgSendU64Ptr = std::mem::transmute(msg_send);

                    let sel_process_info = sel_registerName(c"processInfo".as_ptr());
                    let sel_str = sel_registerName(c"stringWithUTF8String:".as_ptr());
                    let sel_begin = sel_registerName(c"beginActivityWithOptions:reason:".as_ptr());
                    let sel_retain = sel_registerName(c"retain".as_ptr());

                    process_info = send0(ns_process_info_cls, sel_process_info);
                    let reason_str = send_cstr(ns_string_cls, sel_str, reason.as_ptr());
                    if !process_info.is_null() && !reason_str.is_null() {
                        let tok = send_begin(process_info, sel_begin, options, reason_str);
                        if !tok.is_null() {
                            activity = send0(tok, sel_retain);
                        }
                    }
                }
                objc_autoreleasePoolPop(pool);
                if process_info.is_null() || activity.is_null() {
                    None
                } else {
                    Some(Self { process_info, activity })
                }
            }
        }
    }

    impl Drop for ActivityGuard {
        fn drop(&mut self) {
            type MsgSendVoid = unsafe extern "C" fn(*mut c_void, *mut c_void);
            type MsgSendVoidPtr = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void);

            // SAFETY: Matches the retained activity token returned by `beginActivityWithOptions:reason:`.
            unsafe {
                let pool = objc_autoreleasePoolPush();
                let msg_send = objc_msgSend as *const c_void;
                let send_end: MsgSendVoidPtr = std::mem::transmute(msg_send);
                let send_release: MsgSendVoid = std::mem::transmute(msg_send);
                let sel_end = sel_registerName(c"endActivity:".as_ptr());
                let sel_release = sel_registerName(c"release".as_ptr());
                send_end(self.process_info, sel_end, self.activity);
                send_release(self.activity, sel_release);
                objc_autoreleasePoolPop(pool);
            }
        }
    }
}

/// RAII guard promoting macOS threads to `QOS_CLASS_USER_INTERACTIVE` (P-cores) and holding an
/// `NSProcessInfo` `NSActivityUserInitiated | NSActivityLatencyCritical` assertion against App Nap.
#[cfg(target_os = "macos")]
struct MacOsPerfGuard {
    _activity: Option<macos_objc::ActivityGuard>,
}

#[cfg(target_os = "macos")]
impl MacOsPerfGuard {
    fn acquire() -> Self {
        macos_set_current_thread_qos(MACOS_QOS_USER_INTERACTIVE);
        let _ = zakuro_gpu::THREAD_ROLE.set(macos_thread_role);
        // NSActivityUserInitiated (0x00FFFFFF) | NSActivityLatencyCritical (0xFF00000000)
        const ACTIVITY_OPTIONS: u64 = 0x0000_00FF_00FF_FFFF;
        Self {
            _activity: macos_objc::ActivityGuard::acquire(
                ACTIVITY_OPTIONS,
                c"Kid Icarus: Uprising Recompiled emulation",
            ),
        }
    }
}

fn run_with_mode(linked: Option<Linked>, kiu_mode: bool, window_icon: Option<&'static [u8]>) {
    report::init();

    let options = match cli::parse() {
        Ok(options) => options,
        Err(message) => {
            eprintln!("zakuro: {message}");
            std::process::exit(2);
        }
    };
    // the game's icon for a port's program to carry, without playing it
    if let Some(file) = &options.save_icon {
        let saved = options.rom.as_deref().ok_or_else(|| "--save-icon needs a game".to_owned());
        if let Err(message) = saved.and_then(|rom| library::save_icon(Path::new(rom), Path::new(file))) {
            eprintln!("zakuro: {message}");
            std::process::exit(1);
        }
        return;
    }

    #[cfg(windows)]
    let _high_res_timer = HighResTimerGuard::acquire();
    #[cfg(target_os = "macos")]
    let _macos_perf = MacOsPerfGuard::acquire();
    let mut app = init_app(linked, kiu_mode, window_icon, options);

    if app.options.compile_only {
        if app.kiu_mode {
            app.compile_kiu_cli_only();
        } else {
            eprintln!("zakuro: --compile-only is only supported in Kid Icarus: Uprising Recompiled");
            std::process::exit(1);
        }
        return;
    }

    if let Some(frames) = app.options.headless {
        if app.kiu_mode && !app.options.test_pattern {
            app.start_kiu_headless();
        } else {
            app.start();
        }
        if let Some(game) = &mut app.game {
            run_headless(game, frames);
        }
        return;
    }

    if !kiu_mode {
        if let Some(folder) = app.settings.games.clone() {
            app.library.scan(&folder);
        }
    }
    app.audio = if app.options.mute {
        log::info!("audio: disabled by --mute CLI flag");
        None
    } else {
        audio::Audio::open(zakuro_core::AUDIO_SAMPLE_RATE)
            .inspect_err(|error| log::warn!("no sound, {error}"))
            .ok()
    };
    app.apply_volume();
    if let Some(audio) = &app.audio {
        log::info!(
            "audio: opened at {} Hz (mute={}, volume={:.0}%, voice={:.0}%)",
            audio.output_rate(),
            app.settings.mute,
            app.settings.volume * 100.0,
            app.settings.voice_volume * 100.0,
        );
    }

    #[cfg_attr(not(all(unix, not(target_os = "macos"), not(target_os = "android"))), allow(unused_mut))]
    let mut builder = EventLoop::builder();
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        use winit::platform::wayland::EventLoopBuilderExtWayland;
        use winit::platform::x11::EventLoopBuilderExtX11;
        let session = window_system::SessionEnv::from_env();
        let decision = window_system::decide(app.settings.window_system, &session);
        log::info!(
            "window system: {}, {}",
            decision.platform.map_or("none", window_system::Platform::name),
            decision.reason
        );
        match decision.force {
            Some(window_system::Platform::X11) => {
                builder.with_x11();
            }
            Some(window_system::Platform::Wayland) => {
                builder.with_wayland();
            }
            None => {}
        }
        app.menus.window_system = decision.platform;
        app.menus.window_session = session;
    }
    let event_loop = builder.build().expect("create an event loop");
    event_loop.set_control_flow(ControlFlow::Poll);
    if let Err(error) = event_loop.run_app(&mut app) {
        eprintln!("zakuro: {error}");
    }
}

fn init_app(
    linked: Option<Linked>,
    kiu_mode: bool,
    window_icon: Option<&'static [u8]>,
    options: cli::Options,
) -> App {
    let exe_path = std::env::current_exe().ok();
    let storage_paths = storage::resolve_storage_paths(
        options.data.as_deref().map(Path::new),
        options.portable,
        exe_path.as_deref(),
    );
    storage::set_active_mode(storage_paths.mode);
    settings::set_settings_path(storage_paths.settings_path.clone());
    if cfg!(target_os = "android") || storage_paths.mode.is_self_contained() {
        zakuro_gpu::set_pipeline_cache_dir(
            storage_paths
                .data_dir
                .as_ref()
                .map(|d| d.join("cache").join("pipelines")),
        );
    } else {
        zakuro_gpu::set_pipeline_cache_dir(None);
    }
    let data_dir = storage_paths.data_dir.clone();

    let mut settings = Settings::load();
    if kiu_mode {
        settings.language = settings.language.clamp_for_kiu_eur();
    }
    zakuro_core::services::shared_font::set_font_override(settings.font_path.clone());
    #[cfg(target_os = "android")]
    {
        settings.renderer = Renderer::Vulkan;
        zakuro_gpu::set_custom_vulkan_driver_with_name(
            settings.android_custom_driver_path.clone(),
            settings.android_custom_driver_name.clone(),
        );
    }
    let preconfigured_keys = settings::existing_top_level_keys();
    let fresh_kiu_defaults = (linked.is_some() || kiu_mode) && (!settings::exists() || !settings.kiu_defaults_applied);
    // A dedicated port (Kid Icarus: Uprising Recompiled) boots into the flagship
    // 16:9 single-screen Auto merged layout at 1280x720; exact GPU/display quality
    // defaults are selected once the presentation backend probes the active GPU.
    // Preserve any keys already written by RecompLauncher or the user before first launch.
    if fresh_kiu_defaults {
        if !preconfigured_keys.contains("layout") {
            settings.layout = Screens::Auto;
        }
        if !preconfigured_keys.contains("resolution") {
            settings.resolution = 3;
        }
        if !preconfigured_keys.contains("anisotropy") {
            settings.anisotropy = 8;
        }
        if !preconfigured_keys.contains("scale") {
            settings.scale = 3;
        }
        if !preconfigured_keys.contains("frame_interpolation") {
            settings.frame_interpolation = !cfg!(target_os = "android");
        }
        if !preconfigured_keys.contains("show_controls") {
            settings.show_controls = false;
        }
    }
    // the code and the game into memory before play reaches them
    let warm_rom = options.rom.clone().or_else(|| {
        kiu_mode
            .then(|| {
                settings
                    .rom_path
                    .as_ref()
                    .filter(|p| p.is_file())
                    .cloned()
                    .or_else(|| data_dir.as_deref().and_then(find_imported_kiu_rom))
                    .map(|p| p.to_string_lossy().into_owned())
            })
            .flatten()
    });
    warm::start(warm_rom.as_deref());

    // On a brand-new KIU first run (no ROM, no settings.toml, no existing data_dir yet),
    // defer writing settings.toml and zakuro.log to AppData until the user imports a ROM or
    // changes a setting, so toggling Portable / Local mode on the setup screen writes 0 bytes
    // to AppData / System folders.
    let defer_first_run_writes = !cfg!(target_os = "android")
        && kiu_mode
        && options.headless.is_none()
        && warm_rom.is_none()
        && storage_paths.mode == storage::StorageMode::Standard
        && !settings::exists()
        && data_dir.as_ref().is_none_or(|d| !d.exists());

    // the console's own number, made the first time and kept, which tells
    // it apart from others over local wireless
    if settings.console_id == 0 {
        use std::hash::{BuildHasher, Hasher};
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_nanos()));
        settings.console_id = hasher.finish() | 1;
        if !defer_first_run_writes {
            settings.save();
        }
    }

    let mut log_file_opened = false;
    if !defer_first_run_writes {
        if let Some(dir) = &data_dir {
            report::to_file(dir);
            if !updater::is_managed_by_recomplauncher() {
                bring_saves(dir);
            }
            log_file_opened = true;
        }
    }
    log::info!(
        "storage mode: {} (data={}, settings={})",
        storage_paths.mode.label(),
        data_dir.as_ref().map_or_else(|| "none".into(), |p| p.display().to_string()),
        storage_paths
            .settings_path
            .as_ref()
            .map_or_else(|| "none".into(), |p| p.display().to_string()),
    );

    let initial_fullscreen_mode = if settings.window_mode.is_fullscreen_like() {
        settings.window_mode
    } else {
        WindowMode::Borderless
    };

    let (initial_keys, initial_pad) = (settings.keys.clone(), settings.pad.clone());
    let mut app = App {
        keyboard: {
            let mut kb = Keyboard::new(settings.keys.clone());
            kb.set_sprint_mode(settings.sprint_mode);
            kb.set_air_manual_barrel_roll(settings.air_manual_barrel_roll);
            kb.set_walk_by_default(settings.walk_by_default);
            kb
        },
        sprint: input::SprintController::default(),
        last_move_source: MoveSource::Keyboard,
        gamepads: {
            let mut pads = gamepad::Gamepads::new_deferred(settings.pad.clone());
            pads.set_deadzone(settings.pad_deadzone);
            pads
        },
        pad_nav: pad_nav::PadNavigator::new(),
        overlay_was_open: false,
        scale: options.scale.unwrap_or(settings.scale).max(1),
        fmv_upscale_active: 0,
        layout: settings.layout,
        top_shape: settings.top_shape,
        options,
        settings,
        linked,
        kiu_mode,
        kiu_launcher: if kiu_mode {
            KiuLauncher::NeedsRom { notice: None, hovered_file: false }
        } else {
            KiuLauncher::Inactive
        },
        library: Library::new(data_dir.clone()),
        hud_preview: hud_preview::HudPreviewCache::load_from_data_dir(data_dir.as_deref()),
        hud_preview_extract_rx: None,
        hud_preview_extracted_rom: None,
        ui_sfx_bank: ui_sfx::UiSfxBank::default(),
        ui_sfx_extract_rx: None,
        ui_sfx_loaded_rom: None,
        #[cfg(not(target_os = "horizon"))]
        ach_portrait_extract_rx: None,
        #[cfg(not(target_os = "horizon"))]
        ach_portrait_extracted_rom: None,
        data_dir,
        game: None,
        menus: {
            let mut menus = Menus::default();
            menus.slot = 1;
            menus.kiu_mode = kiu_mode;
            menus.storage.sync_from_paths(&storage_paths);
            if let Some(dir) = &storage_paths.data_dir {
                let kiu_pid = 0x0004_0000_0003_0100;
                menus.mods.manifest = zakuro_core::mods::load_manifest(dir, kiu_pid);
                let (loose_tex, loose_rom) = zakuro_core::mods::loose_mods_status(dir, kiu_pid);
                menus.mods.loose_textures = loose_tex;
                menus.mods.loose_romfs = loose_rom;
            }
            menus
        },
        storage: storage_paths,
        defer_first_run_writes,
        preconfigured_keys,
        log_file_opened,
        storage_migration: None,
        storage_size_rx: None,
        storage_leftover_rx: None,
        storage_leftover_cleanup_rx: None,
        jobs: Vec::new(),
        gui: None,
        backend: None,
        window: None,
        surface_suspended: false,
        android_ime_open: false,
        android_ime_focus: None,
        android_ime_dismissed: false,
        android_orientation_code: -1,
        android_secondary_mode_code: -1,
        android_secondary_active: None,
        touch_overlay: touch_overlay::TouchOverlay::default(),
        audio: None,
        mouse_down: false,
        touch_drag_captured: false,
        tilting_from: None,
        cursor: (0.0, 0.0),
        cursor_inside: false,
        cursor_visible: true,
        cursor_grab_pending: false,
        gamepad_hid_cursor: false,
        last_prompt_gamepad: false,
        last_applied_prompts: None,
        has_cursor: false,
        menu_hover: input::MenuHoverTracker::default(),
        gyro_pointer: gyro_pointer::GyroPointer::default(),
        gyro_pointer_on: false,
        gyro_pointer_tap_blocked: false,
        practice_touch_pulse: None,
        last_relative_motion: None,
        absolute_pointer_aim: false,
        abs_pointer_streak: 0,
        pending_cursor_warp: None,
        last_grab_check: Instant::now(),
        manual_aim_off: false,
        aim_untaken: 0,
        last_title_update: Instant::now(),
        last_emulated: None,
        next_frame: Instant::now(),
        next_present: Instant::now(),
        last_coupled_present: None,
        interp_load_guard: InterpLoadGuard::default(),
        texture_dump_for: None,
        live_keys: initial_keys,
        live_pad: initial_pad,
        bindings_flying: false,
        prompts_stale: false,
        monitor_refresh_mhz: None,
        skipped: 0,
        shown: 0,
        shown_fps: 0.0,
        replay_epoch: 0,
        replay_start: Instant::now(),
        last_replay_rendered: None,
        uploaded_screens: [None, None],
        spent: Spent::default(),
        paused: false,
        away: Away::default(),
        fast_forward_key: false,
        focused: true,
        fast_forwarding: false,
        next_shown: Instant::now(),
        stop: false,
        camera: None,
        room: None,
        p2p_client_key: p2p::generate_client_key(),
        room_connecting: None,
        room_has_password: false,
        ws_public_rooms_rx: None,
        public_rooms_rx: None,
        lan_browser: None,
        dlp_guest: None,
        presence: discord::Presence::new(),
        screen_awake: screen_awake::ScreenAwake::new(if kiu_mode { KIU_WINDOW_TITLE } else { "Zakuro" }),
        dlp_own: None,
        wireless_reboot: None,
        maximized_before_full_screen: false,
        resize_after_full_screen: false,
        active_window_mode: WindowMode::Windowed,
        last_fullscreen_mode: initial_fullscreen_mode,
        saved_windowed_size: None,
        saved_windowed_pos: None,
        pending_windowed_restore: None,
        modifiers: ModifiersState::empty(),
        fresh_kiu_defaults,
        window_icon,
        pending_dialog: None,
        updater: updater::Updater::new(),
        last_hud_flying: None,
        zoom_save_deadline: None,
    };
    app.sync_hud_config();
    zakuro_gpu::set_post_fx_config(app.settings.post_fx);
    #[cfg(not(target_os = "horizon"))]
    if let Some(dir) = app.data_dir.as_deref() {
        app.menus.achievements.store = achievements::AchievementStore::load(dir.join("achievements.json"));
        app.menus
            .achievements
            .icons
            .set_cache_dir(Some(hud_rom_assets::ach_icons_cache_dir(dir)));
    }
    if app.storage.mode == storage::StorageMode::Portable {
        app.start_leftover_standard_scan();
    }
    app
}

/// opens a folder in the system's file manager.
/// The gyro pointer, at window position `(x, y)` in physical pixels: a stylus tip, light with
/// a dark rim so it reads on the menus' bright and dark backgrounds alike.
fn draw_gyro_pointer(ctx: &egui::Context, x: f32, y: f32) {
    let ppp = ctx.pixels_per_point();
    let at = egui::pos2(x / ppp, y / ppp);
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("gyro pointer")));
    painter.circle_filled(at + egui::vec2(1.5, 2.0), 13.0, egui::Color32::from_black_alpha(80));
    painter.circle(at, 13.0, egui::Color32::from_rgb(246, 238, 222), egui::Stroke::new(2.5, egui::Color32::from_rgb(38, 30, 26)));
    painter.circle_filled(at, 4.5, egui::Color32::from_rgb(214, 38, 38));
    ctx.request_repaint();
}

/// how long a newly chosen graphics backend waits to be kept before going back.
const BACKEND_TRIAL_TIME: Duration = Duration::from_secs(15);

/// where a title's textures are dumped, as Azahar lays its dump folder out.
fn texture_dump_dir(data_dir: &Path, program_id: u64) -> PathBuf {
    data_dir.join("dump").join("textures").join(format!("{program_id:016X}"))
}

fn show_folder(folder: &Path) {
    #[cfg(target_os = "android")]
    {
        log::info!("android storage path: {}", folder.display());
        return;
    }
    #[cfg(not(target_os = "android"))]
    {
        let program = if cfg!(windows) {
            "explorer"
        } else if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        match std::process::Command::new(program).arg(folder).spawn() {
            // waited for so it leaves nothing behind when it closes
            Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
            Err(error) => log::warn!("showing {}: {error}", folder.display()),
        }
    }
}

/// opens an `https://` URL in the system's default browser (or Android browser Intent).
fn open_external_url(url: &str) {
    #[cfg(target_os = "android")]
    {
        if !android_bridge::open_url(url) {
            log::warn!("android: failed to open external URL {url}");
        }
        return;
    }
    #[cfg(not(target_os = "android"))]
    {
        let mut cmd = if cfg!(windows) {
            let mut c = std::process::Command::new("cmd");
            c.args(["/C", "start", "", url]);
            c
        } else if cfg!(target_os = "macos") {
            let mut c = std::process::Command::new("open");
            c.arg(url);
            c
        } else {
            let mut c = std::process::Command::new("xdg-open");
            c.arg(url);
            c
        };
        match cmd.spawn() {
            Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
            Err(error) => log::warn!("opening URL {url}: {error}"),
        }
    }
}

/// how long ago a state was saved, as a person would say it.
fn ago(time: std::time::SystemTime) -> String {
    let seconds = time.elapsed().map_or(0, |elapsed| elapsed.as_secs());
    match seconds {
        0..60 => "saved just now".into(),
        60..120 => "saved a minute ago".into(),
        120..3600 => format!("saved {} minutes ago", seconds / 60),
        3600..7200 => "saved an hour ago".into(),
        7200..86400 => format!("saved {} hours ago", seconds / 3600),
        86400..172800 => "saved yesterday".into(),
        _ => format!("saved {} days ago", seconds / 86400),
    }
}

/// Discards any save-state files outside the supported 1..=9 slot range (`0.state`, `10.state`, ...).
fn prune_extra_save_states_in_dir(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let stem = file_name
            .strip_suffix(".state.new")
            .or_else(|| file_name.strip_suffix(".state"));
        let Some(stem) = stem else {
            continue;
        };
        if let Ok(slot) = stem.parse::<u32>() {
            if !(1..=9).contains(&slot) && std::fs::remove_file(&path).is_ok() {
                log::info!("discarded save state outside slots 1..=9: {}", path.display());
                removed += 1;
            }
        }
    }
    removed
}

/// saves Zakuro kept in the working directory before it had a place for
/// them, copied there the first time. the old ones stay as they were.
fn bring_saves(data: &Path) {
    let (old, new) = (Path::new("user"), data.join("user"));
    if new.exists() || !old.is_dir() {
        return;
    }
    // a copy cut short is left under another name, and tried again
    let partial = data.join("user.copying");
    let copied = std::fs::remove_dir_all(&partial)
        .or_else(|error| if error.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(error) })
        .and_then(|()| copy_dir(old, &partial))
        .and_then(|()| std::fs::rename(&partial, &new));
    match copied {
        Ok(()) => log::info!("copied the saves in ./user to {}, the old ones stay as they were", new.display()),
        Err(error) => log::warn!("could not copy the saves in ./user to {}, {error}", new.display()),
    }
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// builds a System with no title loaded and both screens filled with a
/// solid color, to check the presentation path (framebuffer config -> guest
/// memory -> window) in isolation from any title's boot logic.
fn paint_test_pattern(config: Config) -> System {
    use zakuro_core::memory::{MemoryRegion, MemoryState, Permission};

    let mut system = System::new(config);

    // ABGR in memory for format 0 (Rgba8), red = 00 00 00 FF?
    let paint = |system: &mut System, screen: Screen, rgba: [u8; 4]| {
        let width = screen.width();
        let height = screen.height();
        let stride = height * 4;
        let size = stride * width;

        let block = system
            .memory
            .phys
            .allocate(MemoryRegion::Base, size)
            .expect("allocate test pattern framebuffer");

        let vaddr = zakuro_core::services::gsp::physical_to_virtual(system, block.addr);
        system.memory.map(
            vaddr,
            block.addr,
            size,
            Permission::READ | Permission::WRITE,
            MemoryState::Shared,
        );

        let mut pixel = [0u8; 4];
        pixel[3] = rgba[0]; // r
        pixel[2] = rgba[1]; // g
        pixel[1] = rgba[2]; // b
        pixel[0] = rgba[3]; // a
        let mut data = Vec::with_capacity(size as usize);
        for _ in 0..(size / 4) {
            data.extend_from_slice(&pixel);
        }
        system.memory.write_physical(block.addr, &data);

        let index = match screen {
            Screen::Top => 0,
            Screen::Bottom => 1,
        };
        system.set_framebuffer(index, 0, block.addr, block.addr, stride, 0);
    };

    paint(&mut system, Screen::Top, [220, 40, 40, 255]); // red
    paint(&mut system, Screen::Bottom, [40, 90, 220, 255]); // blue
    system
}

fn run_headless(game: &mut Running, frames: u64) {
    if let Ok(preset_str) = std::env::var("ZAKURO_POSTFX_PRESET") {
        let preset = match preset_str.trim().to_ascii_lowercase().as_str() {
            "off" => zakuro_gpu::PostFxPreset::Off,
            "cinematic" => zakuro_gpu::PostFxPreset::Cinematic,
            _ => zakuro_gpu::PostFxPreset::NintendoCrisp,
        };
        let mut cfg = zakuro_gpu::PostFxConfig::from_preset(preset);
        if let Ok(sh_str) = std::env::var("ZAKURO_POSTFX_SHADOW_MODE") {
            cfg.shadow_mode = match sh_str.trim().to_ascii_lowercase().as_str() {
                "off" => zakuro_gpu::ShadowMode::Off,
                "contact" | "contact_only" => zakuro_gpu::ShadowMode::ContactOnly,
                _ => zakuro_gpu::ShadowMode::Full3d,
            };
            cfg.sync_preset_label();
        }
        if let Ok(pbr_str) = std::env::var("ZAKURO_POSTFX_PBR") {
            let v = pbr_str.trim().to_ascii_lowercase();
            if v == "off" || v == "0" || v == "false" {
                cfg.pbr_enabled = false;
                cfg.pbr_strength = 0.0;
            } else if let Ok(f) = v.parse::<f32>() {
                cfg.pbr_enabled = f > 0.005;
                cfg.pbr_strength = f.clamp(0.0, 1.5);
            }
            cfg.sync_preset_label();
        }
        if let Ok(ssgi_str) = std::env::var("ZAKURO_POSTFX_SSGI") {
            let v = ssgi_str.trim().to_ascii_lowercase();
            if v == "off" || v == "0" || v == "false" {
                cfg.ssgi_enabled = false;
                cfg.ssgi_strength = 0.0;
            } else if let Ok(f) = v.parse::<f32>() {
                cfg.ssgi_enabled = f > 0.005;
                cfg.ssgi_strength = f.clamp(0.0, 1.5);
            }
            cfg.sync_preset_label();
        }
        if let Ok(tess_str) = std::env::var("ZAKURO_POSTFX_TESS") {
            cfg.tess_mode = match tess_str.trim().to_ascii_lowercase().as_str() {
                "off" | "0" | "false" => zakuro_gpu::MeshTessMode::Off,
                "ultra" | "high" | "2" => zakuro_gpu::MeshTessMode::Ultra,
                _ => zakuro_gpu::MeshTessMode::Balanced,
            };
            cfg.sync_preset_label();
        }
        zakuro_gpu::set_post_fx_config(cfg);
    }
    if let Ok(mode_str) = std::env::var("ZAKURO_POSTFX_SCENE_MODE") {
        let mode = match mode_str.trim().to_ascii_lowercase().as_str() {
            "land" => zakuro_gpu::PostFxSceneMode::LandBattle,
            "air" => zakuro_gpu::PostFxSceneMode::AirBattle,
            "menu" => zakuro_gpu::PostFxSceneMode::Menu2d,
            _ => zakuro_gpu::PostFxSceneMode::Showcase,
        };
        zakuro_gpu::set_post_fx_scene_mode(mode);
        let battle = matches!(mode, zakuro_gpu::PostFxSceneMode::AirBattle | zakuro_gpu::PostFxSceneMode::LandBattle);
        game.system.gpu.set_in_play(battle);
        let flags = game.system.gpu.flags();
        flags.in_battle.store(battle, std::sync::atomic::Ordering::Relaxed);
        flags.active_battle.store(battle, std::sync::atomic::Ordering::Relaxed);
    }
    if let Ok(state_path) = std::env::var("ZAKURO_HEADLESS_STATE") {
        if let Ok(bytes) = std::fs::read(&state_path) {
            if let Err(err) = game.system.load_state(&bytes) {
                eprintln!("headless load_state failed ({state_path}): {err}");
            } else {
                println!("headless loaded state: {state_path}");
            }
        }
    }
    let headless_interp_replay = if let Ok(interp_mode) = std::env::var("ZAKURO_HEADLESS_INTERP") {
        let m = interp_mode.trim().to_ascii_lowercase();
        if m != "off" && m != "0" && m != "false" {
            let use_replay = m == "replay";
            game.system.set_interpolation(true);
            game.system.set_interpolation_replay(use_replay);
            game.system.gpu.flags().skip_screen_sync.store(true, std::sync::atomic::Ordering::Relaxed);
            use_replay
        } else {
            false
        }
    } else {
        false
    };
    let start = Instant::now();
    let mut outcome = FrameOutcome::Completed;
    let mut ran = 0;
    for _ in 0..frames {
        if let Some(replay) = &mut game.replay {
            let input = replay.input(game.frame);
            game.system.set_input(input);
        }
        game.frame += 1;
        outcome = game.system.run_frame();
        ran += 1;
        if outcome != FrameOutcome::Completed {
            break;
        }
    }
    if let Ok(twin_png_path) = std::env::var("ZAKURO_HEADLESS_TWIN_PNG") {
        if headless_interp_replay {
            let _ = game.system.gpu.replay_between(0.5);
        }
        if let Some((pixels, w, h)) = game.system.upright_screen(Screen::Top, true) {
            if let Some(img) = image::RgbaImage::from_raw(w, h, (*pixels).clone()) {
                if let Err(err) = img.save(&twin_png_path) {
                    eprintln!("headless twin png save failed ({twin_png_path}): {err}");
                } else {
                    println!("headless saved twin screen {w}x{h} -> {twin_png_path}");
                }
            }
        } else {
            eprintln!("headless twin screen not available");
        }
    }
    if let Ok(png_path) = std::env::var("ZAKURO_HEADLESS_PNG") {
        let (pixels, w, h) = game
            .system
            .upright_screen(Screen::Top, false)
            .unwrap_or_else(|| game.system.read_screen_scaled(Screen::Top));
        if let Some(img) = image::RgbaImage::from_raw(w, h, (*pixels).clone()) {
            if let Err(err) = img.save(&png_path) {
                eprintln!("headless png save failed ({png_path}): {err}");
            } else {
                println!("headless saved top screen {w}x{h} -> {png_path}");
            }
        }
    }
    let elapsed = start.elapsed();
    println!("{outcome:?} after {ran} frames in {elapsed:.2?}");
    println!(
        "{:.1} MIPS, {}",
        game.system.cpu.cycles as f64 / elapsed.as_secs_f64() / 1e6,
        game.system.status_line()
    );
    #[cfg(not(target_os = "horizon"))]
    if zakuro_core::lockstep::is_enabled() {
        let (blocks, insns) = zakuro_core::lockstep::stats();
        println!("lockstep: verified {blocks} blocks ({insns} guest insns), 0 mismatches");
    }
    if !game.system.fatal_errors.is_empty() {
        println!("fatal errors: {}", game.system.fatal_errors.join("; "));
    }
    for (thread, pc, hits) in game.system.hot_spots(10) {
        println!("  hot {thread:<8} 0x{pc:08X} {hits}");
    }
}

/// frames without a game override saying the game is in play before it is
/// taken to be in a menu. the overrides say it once a tick, every second
/// frame for Kid Icarus.
const IN_PLAY_QUIET: u32 = 10;

/// a game being played.
struct Running {
    system: System,
    path: PathBuf,
    name: String,
    /// the inputs written down, ZAKURO_RECORD=file, for playing the run
    /// back.
    recorder: Option<zakuro_core::replay::Recorder>,
    /// the inputs a recording wrote down, ZAKURO_REPLAY=file, played back in
    /// place of the keyboard's and the controllers', and the frames run.
    replay: Option<zakuro_core::replay::Replay>,
    frame: u64,
    last_secondary_frame: u64,
    /// frames run since counting_since, for the frame rate.
    frames: u32,
    counting_since: Instant,
    fps: f32,
    /// frames since a game override last said the title is in play.
    out_of_play: u32,
    /// the game override last said the player is flying, not on foot.
    flying: bool,
    /// most recent non-zero `GAME_*` mode reported by KIU overrides (`0` when out of play).
    game_mode: u32,
    /// true when running Kid Icarus: Uprising (USA or Europe), enabling the shared 16:9 single-screen UI.
    is_kiu: bool,
    /// shared KIU 16:9 merged-hub & pause state machine.
    kiu: kiu_common::KiuUiState,
    /// RomFS byte-range index for live KIU chapter/multiplayer detection (Discord Rich Presence).
    chapter_index: discord::RomChapterIndex,
    /// Most recently loaded KIU chapter or multiplayer stage (cleared when returning to menus).
    detected_stage: Option<discord::DetectedStage>,
    /// one-shot trigger to toggle classic LargeTop vs merged 16:9 hub (F2 / R3).
    toggle_bottom_pressed: bool,
    /// when the game started, in seconds since 1970, for Discord.
    started: u64,
    /// RecompLauncher Achievements (`RL_SESSION`) IPC client (inert when unset).
    #[cfg(not(target_os = "horizon"))]
    recomp_ach: recomp_ach::Client,
    /// KIU save-slot baseline tracker for live achievement/leaderboard events.
    #[cfg(not(target_os = "horizon"))]
    kiu_save_tracker: recomp_ach::KiuSaveTracker,
    /// Guest address of KIU's `SoundEngine*` singleton (resolved via `.text` scan at boot).
    kiu_sound_engine_ptr: Option<u32>,
    /// True once host Voice Lines volume scaling has modified `nw::snd::SoundPlayer::mVolume`.
    kiu_voice_vol_active: bool,
    /// Last observed `kiu_common::native_60fps_active()` state so transitions reset interpolation pacing cleanly.
    prev_native_60fps_active: bool,
}

impl Running {
    fn new(mut system: System, path: PathBuf, name: String) -> Running {
        let is_kiu = system
            .title
            .as_ref()
            .is_some_and(|title| kiu_common::is_kiu_program_id(title.program_id()));
        let chapter_index = if is_kiu {
            system
                .title
                .as_ref()
                .map(discord::RomChapterIndex::from_title)
                .unwrap_or_default()
        } else {
            discord::RomChapterIndex::default()
        };
        let kiu_sound_engine_ptr = if is_kiu {
            let text = system.title.as_ref().map(|t| (t.exheader.text.address, t.exheader.text.size));
            text.and_then(|(addr, size)| find_kiu_sound_engine_ptr(&mut system.memory, addr, size))
        } else {
            None
        };
        #[cfg(not(target_os = "horizon"))]
        let mut recomp_ach = recomp_ach::Client::from_env();
        #[cfg(not(target_os = "horizon"))]
        if system.cheats.iter().any(|cheat| cheat.enabled && !cheat.builtin) {
            recomp_ach.casual("cheats");
        }
        Running {
            system,
            path,
            name,
            recorder: None,
            replay: None,
            frame: 0,
            last_secondary_frame: u64::MAX,
            frames: 0,
            counting_since: Instant::now(),
            fps: 0.0,
            out_of_play: u32::MAX,
            flying: false,
            game_mode: 0,
            is_kiu,
            kiu: kiu_common::KiuUiState::new(),
            chapter_index,
            detected_stage: None,
            toggle_bottom_pressed: false,
            started: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs()),
            #[cfg(not(target_os = "horizon"))]
            recomp_ach,
            #[cfg(not(target_os = "horizon"))]
            kiu_save_tracker: recomp_ach::KiuSaveTracker::new(),
            kiu_sound_engine_ptr,
            kiu_voice_vol_active: false,
            prev_native_60fps_active: false,
        }
    }

    fn count_frame(&mut self) {
        self.frames += 1;
        let elapsed = self.counting_since.elapsed();
        if elapsed >= Duration::from_millis(500) {
            self.fps = self.frames as f32 / elapsed.as_secs_f32();
            self.frames = 0;
            self.counting_since = Instant::now();
        }
    }
}

/// Scans KIU's loaded `.text` segment once to locate the guest pointer holding the
/// `SoundEngine*` singleton (e.g. `0x00D638BC` on USA, region-independent across USA/EUR/JPN).
fn find_kiu_sound_engine_ptr(
    memory: &mut zakuro_core::memory::Memory,
    text_addr: u32,
    text_size: u32,
) -> Option<u32> {
    const SIG: [u8; 32] = [
        0xC8, 0x1A, 0xB4, 0xEE,
        0x60, 0x9A, 0xB0, 0xEE,
        0x10, 0xFA, 0xF1, 0xEE,
        0x03, 0x00, 0x00, 0x3A,
        0x10, 0x0A, 0x11, 0xEE,
        0xFE, 0x05, 0x50, 0xE3,
        0x61, 0x8A, 0xB0, 0xCE,
        0x41, 0x8A, 0xB0, 0xDE,
    ];
    let size = usize::try_from(text_size).ok()?;
    if size < SIG.len() + 12 || size > 32 * 1024 * 1024 {
        return None;
    }
    let mut code = vec![0u8; size];
    memory.read_bytes(text_addr, &mut code);
    let mut off = 0usize;
    while off + SIG.len() + 4 <= code.len() {
        if code[off..off + SIG.len()] == SIG {
            let ldr_off = off + SIG.len();
            let ldr = u32::from_le_bytes(code[ldr_off..ldr_off + 4].try_into().ok()?);
            if (ldr & 0xFFFF_F000) == 0xE59F_4000 {
                let imm = (ldr & 0x0FFF) as usize;
                let lit_off = ldr_off + 8 + imm;
                if lit_off + 4 <= code.len() {
                    let ptr_addr = u32::from_le_bytes(code[lit_off..lit_off + 4].try_into().ok()?);
                    if (0x0010_0000..0x4000_0000).contains(&ptr_addr) && (ptr_addr & 3) == 0 {
                        log::info!("kiu: resolved SoundEngine singleton pointer at 0x{ptr_addr:08X}");
                        return Some(ptr_addr);
                    }
                }
            }
        }
        off += 4;
    }
    None
}

#[inline]
fn mem_read_u32(memory: &mut zakuro_core::memory::Memory, addr: u32) -> u32 {
    let mut buf = [0u8; 4];
    memory.read_bytes(addr, &mut buf);
    u32::from_le_bytes(buf)
}

#[inline]
fn mem_read_u8(memory: &mut zakuro_core::memory::Memory, addr: u32) -> u8 {
    let mut buf = [0u8; 1];
    memory.read_bytes(addr, &mut buf);
    buf[0]
}

#[inline]
fn mem_write_u32(memory: &mut zakuro_core::memory::Memory, addr: u32, val: u32) {
    memory.write_bytes(addr, &val.to_le_bytes());
}

/// Scales KIU's live `nw::snd::SoundPlayer` Voice category (`cat == 1`) volume by
/// `voice_volume` (`0.0..=2.0`) relative to KIU's own unmodified Voice category setting
/// (`[engine + 524]`). Works mid-sentence without modifying `01.SAV`, preserving KIU's
/// in-game Sound Options slider and Dialogue On/Off toggle.
fn sync_kiu_voice_volume(
    memory: &mut zakuro_core::memory::Memory,
    sound_engine_ptr: u32,
    voice_volume: f32,
    active: &mut bool,
) {
    let scale = voice_volume.clamp(0.0, 2.0);
    let is_default = (scale - 1.0).abs() < 1e-4;
    if is_default && !*active {
        return;
    }

    let engine = mem_read_u32(memory, sound_engine_ptr);
    if !(0x0010_0000..0x4000_0000).contains(&engine) || (engine & 3) != 0 {
        return;
    }
    if mem_read_u8(memory, engine.wrapping_add(232)) == 0 {
        return;
    }

    let kiu_voice = f32::from_bits(mem_read_u32(memory, engine.wrapping_add(524)));
    if !kiu_voice.is_finite() || !(0.0..=2.0).contains(&kiu_voice) {
        return;
    }
    let desired_bits = (kiu_voice * scale).clamp(0.0, 2.0).to_bits();

    let sentinel = mem_read_u32(memory, engine.wrapping_add(532));
    let mut node = mem_read_u32(memory, engine.wrapping_add(536));
    let mut touched_any = false;
    for _ in 0..64 {
        if !(0x0010_0000..0x4000_0000).contains(&node) || (node & 3) != 0 {
            break;
        }
        let entry = mem_read_u32(memory, node);
        if entry == 0 || entry == sentinel || (entry & 3) != 0 || !(0x0010_0000..0x4000_0000).contains(&entry) {
            break;
        }
        if mem_read_u8(memory, entry.wrapping_add(22)) as i8 == 1 {
            let count = mem_read_u32(memory, entry.wrapping_add(624)).min(64);
            let players = mem_read_u32(memory, entry.wrapping_add(628));
            if (0x0010_0000..0x4000_0000).contains(&players) && (players & 3) == 0 {
                for i in 0..count {
                    let vol_addr = players.wrapping_add(i * 72 + 44);
                    if mem_read_u32(memory, vol_addr) != desired_bits {
                        mem_write_u32(memory, vol_addr, desired_bits);
                    }
                    touched_any = true;
                }
            }
        }
        let next = mem_read_u32(memory, node.wrapping_add(4));
        if next == 0 || next == node {
            break;
        }
        node = next;
    }

    if is_default {
        if touched_any {
            *active = false;
        }
    } else if touched_any {
        *active = true;
    }
}

const KIU_WINDOW_TITLE: &str = "Kid Icarus: Uprising Recompiled";
const KIU_ROM_HINT: &str = "Select or drag and drop a decrypted .3ds, .cci, .zcci, or .cia dump onto this window. It will be copied into app data once.";
const KIU_IMPORTED_STEM: &str = "kid_icarus_uprising";
const KIU_ROM_EXTS: &[&str] = &["cci", "3ds", "zcci", "cia", "cxi", "zcxi", "zcia"];

const KIU_STAGE_IMPORTING: u8 = 0;
const KIU_STAGE_COMPILING: u8 = 1;
const KIU_STAGE_SAVING_CACHE: u8 = 2;
const KIU_STAGE_STARTING: u8 = 3;

struct KiuCompileProgress {
    copy_done: std::sync::atomic::AtomicU64,
    copy_total: std::sync::atomic::AtomicU64,
    importing: std::sync::atomic::AtomicBool,
    done: std::sync::atomic::AtomicUsize,
    total: std::sync::atomic::AtomicUsize,
    stage: std::sync::atomic::AtomicU8,
}

struct KiuPreparedBoot {
    rom_path: PathBuf,
    title: zakuro_fs::Title,
    code_bytes: Vec<u8>,
    modded: bool,
    loaded: Option<zakuro_core::zakuro_aot::LoadedAot>,
}

struct KiuCompileJob {
    progress: std::sync::Arc<KiuCompileProgress>,
    receiver: std::sync::mpsc::Receiver<Result<KiuPreparedBoot, String>>,
}

impl KiuCompileJob {
    fn ui_status(&self) -> (String, f32, String) {
        use std::sync::atomic::Ordering::Relaxed;
        let stage = self.progress.stage.load(Relaxed);
        let importing = self.progress.importing.load(Relaxed);
        let copy_done = self.progress.copy_done.load(Relaxed);
        let copy_total = self.progress.copy_total.load(Relaxed);
        let done = self.progress.done.load(Relaxed);
        let total = self.progress.total.load(Relaxed);
        match stage {
            KIU_STAGE_IMPORTING => {
                let frac = if copy_total > 0 {
                    (copy_done as f32 / copy_total as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let done_mib = copy_done as f64 / (1024.0 * 1024.0);
                let total_mib = copy_total as f64 / (1024.0 * 1024.0);
                let detail = if copy_total > 0 {
                    format!("Copying ROM into app data ({done_mib:.0} / {total_mib:.0} MiB)...")
                } else {
                    "Copying ROM into app data...".to_owned()
                };
                ("Importing Game Data...".to_owned(), (0.02 + frac * 0.43).clamp(0.02, 0.45), detail)
            }
            KIU_STAGE_COMPILING if total == 0 => {
                let base = if importing { 0.46 } else { 0.04 };
                (
                    "Analyzing Kid Icarus: Uprising...".to_owned(),
                    base,
                    "Discovering ARMv6K & Thumb-1 functions and jump tables...".to_owned(),
                )
            }
            KIU_STAGE_COMPILING => {
                let (base, span) = if importing { (0.45, 0.45) } else { (0.05, 0.85) };
                let frac = base + (done as f32 / total as f32).clamp(0.0, 1.0) * span;
                (
                    "Compiling Native Code Cache...".to_owned(),
                    frac.max(base),
                    format!("Compiling ARMv6K & VFPv2 functions ({done} / {total})..."),
                )
            }
            KIU_STAGE_SAVING_CACHE => (
                "Saving Code Cache...".to_owned(),
                0.93,
                "Writing compiled .aot cache to disk...".to_owned(),
            ),
            _ => (
                "Starting Game...".to_owned(),
                0.98,
                "Preparing executable memory and launching...".to_owned(),
            ),
        }
    }
}

enum KiuLauncher {
    Inactive,
    NeedsRom {
        notice: Option<kiu_common::RomNotice>,
        hovered_file: bool,
    },
    Compiling(KiuCompileJob),
    Playing,
}

fn kiu_game_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("game")
}

fn kiu_imported_rom_path(data_dir: &Path, source: &Path) -> PathBuf {
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .filter(|e| KIU_ROM_EXTS.contains(&e.as_str()))
        .unwrap_or_else(|| "cci".to_owned());
    kiu_game_dir(data_dir).join(format!("{KIU_IMPORTED_STEM}.{ext}"))
}

fn find_imported_kiu_rom(data_dir: &Path) -> Option<PathBuf> {
    let dir = kiu_game_dir(data_dir);
    KIU_ROM_EXTS
        .iter()
        .map(|ext| dir.join(format!("{KIU_IMPORTED_STEM}.{ext}")))
        .find(|p| p.is_file())
}

fn same_file_path(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => a == b,
    }
}

/// Returns `true` iff `source` resides inside `<data_dir>/imported/` (the temporary
/// staging area used by Android SAF pickers and `content://` launch intents).
/// External user paths outside `<data_dir>/imported/` always return `false` so they
/// are never moved or deleted.
fn is_temp_imported_path(source: &Path, data_dir: &Path) -> bool {
    let imported_root = data_dir.join("imported");
    match (std::fs::canonicalize(&imported_root), std::fs::canonicalize(source)) {
        (Ok(root), Ok(src)) => src != root && src.starts_with(&root),
        _ => false,
    }
}

fn import_kiu_rom(
    source: &Path,
    data_dir: &Path,
    progress: Option<&KiuCompileProgress>,
) -> Result<PathBuf, String> {
    use std::io::{Read, Write};
    use std::sync::atomic::Ordering::Relaxed;

    let dest = kiu_imported_rom_path(data_dir, source);
    if same_file_path(source, &dest) {
        return Ok(dest);
    }

    let from_temp_import = is_temp_imported_path(source, data_dir);

    let game_dir = kiu_game_dir(data_dir);
    std::fs::create_dir_all(&game_dir)
        .map_err(|err| format!("could not create {}: {err}", game_dir.display()))?;

    let total_bytes = std::fs::metadata(source)
        .map_err(|err| format!("could not inspect {}: {err}", source.display()))?
        .len();
    if let Some(p) = progress {
        p.importing.store(true, Relaxed);
        p.copy_total.store(total_bytes, Relaxed);
        p.copy_done.store(0, Relaxed);
        p.stage.store(KIU_STAGE_IMPORTING, Relaxed);
    }

    let started = Instant::now();
    // When importing a temporary Android SAF copy staged under `<data_dir>/imported/`,
    // move it directly into `<data_dir>/game/` when on the same filesystem (instant,
    // zero extra 2 GB). If rename fails (e.g. cross-device), fall back to atomic copy
    // and delete the temp copy once finalized.
    let moved_in_place = if from_temp_import && std::fs::rename(source, &dest).is_ok() {
        if let Some(p) = progress {
            p.copy_done.store(total_bytes, Relaxed);
        }
        true
    } else {
        false
    };

    let copied = if moved_in_place {
        total_bytes
    } else {
        let ext = dest.extension().and_then(|e| e.to_str()).unwrap_or("cci");
        let tmp_path = dest.with_extension(format!("{ext}.tmp"));
        let copy_res = (|| -> std::io::Result<u64> {
            let mut reader = std::fs::File::open(source)?;
            let mut writer = std::fs::File::create(&tmp_path)?;
            let mut buf = vec![0u8; 4 << 20];
            let mut copied = 0u64;
            loop {
                let n = reader.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                writer.write_all(&buf[..n])?;
                copied += n as u64;
                if let Some(p) = progress {
                    p.copy_done.store(copied, Relaxed);
                }
            }
            writer.flush()?;
            Ok(copied)
        })();

        let bytes = match copy_res {
            Ok(bytes) => bytes,
            Err(err) => {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(format!("could not copy ROM into {}: {err}", dest.display()));
            }
        };

        if let Err(err) = std::fs::rename(&tmp_path, &dest) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(format!("could not finalize imported ROM {}: {err}", dest.display()));
        }

        if from_temp_import {
            if let Err(err) = std::fs::remove_file(source) {
                log::warn!("kiu: could not remove temporary imported ROM {}: {err}", source.display());
            }
        }
        bytes
    };

    // Remove any previously imported copy with a different extension so we keep only one copy.
    for other_ext in KIU_ROM_EXTS {
        let stale = game_dir.join(format!("{KIU_IMPORTED_STEM}.{other_ext}"));
        if stale != dest && stale.is_file() {
            let _ = std::fs::remove_file(&stale);
        }
    }

    let verb = if moved_in_place { "moved" } else { "imported" };
    log::info!(
        "kiu: {verb} ROM ({:.1} MiB) to {} in {:.2?}",
        copied as f64 / (1024.0 * 1024.0),
        dest.display(),
        started.elapsed()
    );
    Ok(dest)
}

/// Converts queued Android IME text deltas and special keycodes (`DEL`, `ENTER`,
/// `NUMPAD_ENTER`, `ESCAPE`) into synthetic `egui::Event` entries in exact FIFO order.
/// Newlines inside committed/pasted text become `egui::Key::Enter` press+release pairs
/// so multiline `egui::TextEdit` widgets (e.g. Cheats) accept multiline paste & Return.
fn android_ime_egui_events(ime_events: Vec<android_bridge::AndroidImeEvent>) -> Vec<egui::Event> {
    let push_key = |out: &mut Vec<egui::Event>, key: egui::Key| {
        out.push(egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        out.push(egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: false,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
    };
    let mut events = Vec::with_capacity(ime_events.len() * 2);
    for ev in ime_events {
        match ev {
            android_bridge::AndroidImeEvent::Text(text) => {
                if text.is_empty() {
                    continue;
                }
                let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
                for (idx, part) in normalized.split('\n').enumerate() {
                    if idx > 0 {
                        push_key(&mut events, egui::Key::Enter);
                    }
                    if !part.is_empty() {
                        events.push(egui::Event::Text(part.to_owned()));
                    }
                }
            }
            android_bridge::AndroidImeEvent::SpecialKey(code) => {
                let key = match code {
                    android_bridge::keycode::DEL => Some(egui::Key::Backspace),
                    android_bridge::keycode::ENTER | android_bridge::keycode::NUMPAD_ENTER => Some(egui::Key::Enter),
                    android_bridge::keycode::ESCAPE => Some(egui::Key::Escape),
                    _ => None,
                };
                if let Some(key) = key {
                    push_key(&mut events, key);
                }
            }
        }
    }
    events
}

fn kiu_cache_path(data_dir: Option<&Path>, program_id: u64, text_hash: u64) -> PathBuf {
    let base = data_dir.map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
    base.join("cache").join(format!(
        "aot_v{}_{}_{program_id:016X}_{text_hash:016X}.aot",
        zakuro_core::zakuro_aot::FORMAT_VERSION,
        std::env::consts::ARCH,
    ))
}

fn prepare_kiu_rom(
    rom_path: &Path,
    data_dir: Option<&Path>,
    _japanese_voices: bool,
) -> Result<(zakuro_fs::Title, Vec<u8>, bool, u64), kiu_common::RomNotice> {
    let mut title = kiu_common::validate_kiu_rom(rom_path, KIU_ROM_HINT)?;
    zakuro_core::mods::apply_exheader(&mut title, data_dir);
    let (code_bytes, modded) = zakuro_core::mods::code(&title, data_dir).map_err(|err| {
        let name = rom_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("rom");
        kiu_common::RomNotice::unreadable(name, &err.to_string())
    })?;
    let text_hash = zakuro_core::zakuro_aot::discover::Image::text_hash(&title.exheader, &code_bytes);
    Ok((title, code_bytes, modded, text_hash))
}

fn attach_kiu_overrides(
    loaded: zakuro_core::zakuro_aot::LoadedAot,
    program_id: u64,
    text_hash: u64,
) -> zakuro_core::zakuro_aot::LoadedAot {
    #[cfg(not(target_os = "horizon"))]
    if zakuro_core::lockstep::is_enabled() {
        static WARNED: std::sync::Once = std::sync::Once::new();
        WARNED.call_once(|| {
            log::warn!("lockstep verification enabled: skipping KIU native AOT overrides");
        });
        return loaded;
    }
    kiu_common::set_kiu_bss_shift_for_program(program_id);
    let overrides = kiu_common::overrides_for(program_id, text_hash);
    if overrides.is_empty() && kiu_common::is_kiu_program_id(program_id) {
        log::warn!(
            "kiu: 0 native AOT overrides matched for program_id={program_id:016X} text_hash={text_hash:016X} (unsupported ROM revision or modified .code)"
        );
    } else {
        log::info!(
            "kiu: attached {} native AOT overrides for {program_id:016X} (text_hash={text_hash:016X})",
            overrides.len()
        );
    }
    loaded
        .with_overrides(overrides)
        .with_plugin_state(kiu_common::default_plugin_state())
}

fn load_kiu_aot_cache(
    cache_path: &Path,
    program_id: u64,
    text_hash: u64,
) -> Option<zakuro_core::zakuro_aot::LoadedAot> {
    if !cache_path.is_file() {
        return None;
    }
    let started = Instant::now();
    let file = match std::fs::File::open(cache_path) {
        Ok(f) => f,
        Err(err) => {
            log::warn!("kiu: could not open AOT cache {}: {err}", cache_path.display());
            return None;
        }
    };
    let reader = std::io::BufReader::new(file);
    match zakuro_core::zakuro_aot::LoadedAot::read_exec(reader) {
        Ok(loaded) if loaded.program_id == program_id && loaded.text_hash == text_hash => {
            log::info!(
                "kiu: loaded AOT cache {} in {:.0}ms",
                cache_path.display(),
                started.elapsed().as_secs_f64() * 1000.0
            );
            Some(attach_kiu_overrides(loaded, program_id, text_hash))
        }
        Ok(_) => {
            log::warn!("kiu: AOT cache {} header mismatch, rebuilding", cache_path.display());
            let _ = std::fs::remove_file(cache_path);
            None
        }
        Err(err) => {
            log::warn!("kiu: AOT cache {} load failed ({err}), rebuilding", cache_path.display());
            let _ = std::fs::remove_file(cache_path);
            None
        }
    }
}

fn save_kiu_aot_cache(
    cache_path: &Path,
    image: &zakuro_core::zakuro_aot::AotImage,
) -> std::io::Result<()> {
    if let Some(parent) = cache_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp_path = cache_path.with_extension("aot.tmp");
    let write_res = std::fs::File::create(&tmp_path).and_then(|file| {
        let mut writer = std::io::BufWriter::with_capacity(1 << 20, file);
        image.write_to(&mut writer)
    });
    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }
    if let Err(err) = std::fs::rename(&tmp_path, cache_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

fn compile_and_cache_kiu_aot(
    title: &zakuro_fs::Title,
    code_bytes: &[u8],
    text_hash: u64,
    cache_path: &Path,
    progress: Option<&KiuCompileProgress>,
) -> Result<zakuro_core::zakuro_aot::LoadedAot, String> {
    use std::sync::atomic::Ordering::Relaxed;
    let program_id = title.program_id();
    let hints = kiu_common::builtin_hints(program_id, text_hash);
    let override_addrs: Vec<u32> = kiu_common::overrides_for(program_id, text_hash)
        .iter()
        .map(|&(addr, _)| addr)
        .collect();
    if let Some(p) = progress {
        p.stage.store(KIU_STAGE_COMPILING, Relaxed);
    }
    let t0 = Instant::now();
    let image = zakuro_core::zakuro_aot::compile_title(
        program_id,
        &title.exheader,
        code_bytes,
        &override_addrs,
        &hints,
        kiu_common::aot_compile_options(program_id),
        |done, total| {
            if let Some(p) = progress {
                p.done.store(done, Relaxed);
                p.total.store(total, Relaxed);
            }
        },
    );
    log::info!(
        "kiu: compiled {:.2} MiB native AOT in {:.2?}",
        image.code_bytes().len() as f64 / (1024.0 * 1024.0),
        t0.elapsed()
    );
    if let Some(p) = progress {
        p.stage.store(KIU_STAGE_SAVING_CACHE, Relaxed);
    }
    match save_kiu_aot_cache(cache_path, &image) {
        Ok(()) => log::info!("kiu: saved AOT cache to {}", cache_path.display()),
        Err(err) => log::warn!("kiu: could not save AOT cache {}: {err}", cache_path.display()),
    }
    if let Some(p) = progress {
        p.stage.store(KIU_STAGE_STARTING, Relaxed);
    }
    let loaded = image.into_loaded_exec()?;
    Ok(attach_kiu_overrides(loaded, program_id, text_hash))
}

/// Which input source most recently drove Pit's movement so Keyboard & Mouse and
/// Controller can use completely independent on-foot Sprint / Dodge modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MoveSource {
    Keyboard,
    Gamepad,
}

/// Display cutout / rounded-corner safe-area insets `[left, top, right, bottom]` in egui logical points.
/// Android reports insets in native density-independent pixels (`px / native_scale`), so when egui
/// applies an adaptive UI zoom (`ui_scale = native_scale * zoom`), we rescale accordingly so the
/// cutout clearance matches the exact physical notch/punch-hole edges.
#[inline]
fn touch_safe_insets(native_scale: f32, ui_scale: f32) -> [f32; 4] {
    let raw = android_bridge::safe_insets();
    let ratio = if ui_scale > 0.01 { (native_scale / ui_scale).clamp(0.5, 2.5) } else { 1.0 };
    [raw[0] * ratio, raw[1] * ratio, raw[2] * ratio, raw[3] * ratio]
}

/// Resolves the active on-foot Sprint / Dodge mode and whether its dedicated sprint
/// button is currently held, keeping Keyboard & Mouse (`kb_mode`) and Controller
/// (`pad_mode`) completely independent.
fn resolve_active_sprint(
    kb_mode: settings::SprintMode,
    pad_mode: settings::SprintMode,
    kb_moving: bool,
    pad_moving: bool,
    kb_sprint_held: bool,
    pad_sprint_held: bool,
    last_move_source: &mut MoveSource,
) -> (settings::SprintMode, bool) {
    let kb_dedicated_held = kb_mode.is_dedicated() && kb_sprint_held;
    let pad_dedicated_held = pad_mode.is_dedicated() && pad_sprint_held;
    if pad_dedicated_held || (pad_moving && !kb_moving && !kb_dedicated_held) {
        *last_move_source = MoveSource::Gamepad;
    } else if kb_dedicated_held || kb_moving {
        *last_move_source = MoveSource::Keyboard;
    }
    if kb_dedicated_held {
        (kb_mode, true)
    } else if pad_dedicated_held {
        (pad_mode, true)
    } else {
        let mode = match *last_move_source {
            MoveSource::Keyboard => kb_mode,
            MoveSource::Gamepad => pad_mode,
        };
        (mode, false)
    }
}

enum ActiveRoom {
    Direct {
        // Drop order matters: disconnect member before stopping local server / advertiser.
        conn: zakuro_core::room::Connection,
        lan: Option<lan_discovery::LanAdvertiser>,
        server: Option<zakuro_core::room::Server>,
    },
    P2pHost(p2p::P2pHost),
    P2pClient(p2p::P2pConnection),
    PublicWs(ws_room::WsRoomConnection),
    Citra {
        conn: citra_room::CitraRoomConnection,
        address: String,
    },
}

impl ActiveRoom {
    fn room_name(&self) -> String {
        match self {
            Self::Direct { conn, .. } => conn.room().to_owned(),
            Self::P2pHost(host) => host.room_name(),
            Self::P2pClient(client) => client.room_name(),
            Self::PublicWs(conn) => conn.room_name(),
            Self::Citra { conn, .. } => conn.room_name(),
        }
    }

    fn room_description(&self) -> Option<String> {
        match self {
            Self::PublicWs(conn) => conn.description(),
            Self::Citra { conn, .. } => {
                let d = conn.room_description();
                (!d.is_empty()).then_some(d)
            }
            _ => None,
        }
    }

    fn room_region(&self) -> Option<String> {
        match self {
            Self::PublicWs(conn) => conn.region_label(),
            _ => None,
        }
    }

    fn ip_protected(&self) -> bool {
        match self {
            Self::PublicWs(_) => true,
            Self::P2pHost(host) => host.is_relay_only(),
            Self::P2pClient(client) => client.is_relay_only(),
            Self::Direct { .. } | Self::Citra { .. } => false,
        }
    }

    fn room_address(&self) -> Option<String> {
        match self {
            Self::Citra { address, .. } => Some(address.clone()),
            _ => None,
        }
    }

    fn open(&self) -> bool {
        match self {
            Self::Direct { conn, .. } => conn.open(),
            Self::P2pHost(host) => host.open(),
            Self::P2pClient(client) => client.open(),
            Self::PublicWs(conn) => conn.open(),
            Self::Citra { conn, .. } => conn.open(),
        }
    }

    fn members(&self) -> Vec<zakuro_core::room::Member> {
        match self {
            Self::Direct { conn, .. } => conn.members(),
            Self::P2pHost(host) => host.members(),
            Self::P2pClient(client) => client.members(),
            Self::PublicWs(conn) => conn.members(),
            Self::Citra { conn, .. } => conn.members(),
        }
    }

    fn playing(&self, game: &str, title_id: u64) {
        match self {
            Self::Direct { conn, lan, .. } => {
                conn.playing(game);
                if let Some(adv) = lan {
                    adv.update_state(conn.members().len().max(1), game);
                }
            }
            Self::P2pHost(host) => host.backend().playing(game),
            Self::P2pClient(client) => client.playing(game),
            Self::PublicWs(conn) => conn.playing(game),
            Self::Citra { conn, .. } => conn.set_game_info(game, title_id),
        }
    }

    fn link(&self) -> zakuro_core::room::Link {
        match self {
            Self::Direct { conn, .. } => conn.link(),
            Self::P2pHost(host) => host.link(),
            Self::P2pClient(client) => client.link(),
            Self::PublicWs(conn) => conn.link(),
            Self::Citra { conn, .. } => conn.link(),
        }
    }

    fn ping_ms(&self) -> Option<u32> {
        match self {
            Self::Direct { server, conn, .. } => {
                if server.is_some() {
                    None
                } else {
                    conn.ping_ms()
                }
            }
            Self::P2pHost(host) => host.max_peer_rtt_ms(),
            Self::P2pClient(client) => client.ping_ms(),
            Self::PublicWs(conn) => conn.ping_ms(),
            Self::Citra { conn, .. } => conn.ping_ms(),
        }
    }

    fn p2p_path_info(&self) -> Option<p2p::P2pPathInfo> {
        match self {
            Self::P2pClient(client) => client.path_info(),
            _ => None,
        }
    }

    fn peer_path_info(&self, mac: zakuro_core::room::Mac) -> Option<p2p::P2pPathInfo> {
        match self {
            Self::P2pHost(host) => host.peer_path_info(mac),
            _ => None,
        }
    }

    fn invite_code(&self) -> Option<&str> {
        match self {
            Self::Direct { .. } | Self::Citra { .. } => None,
            Self::P2pHost(host) => Some(host.invite_code()),
            Self::P2pClient(client) => Some(client.invite_code()),
            Self::PublicWs(conn) => conn.invite_code(),
        }
    }

    fn lan_port(&self) -> Option<u16> {
        match self {
            Self::Direct { server, .. } => server.as_ref().map(|s| s.port()),
            Self::P2pHost(_) | Self::P2pClient(_) | Self::PublicWs(_) | Self::Citra { .. } => None,
        }
    }

    fn lan_nonce(&self) -> Option<u64> {
        match self {
            Self::Direct { lan, .. } => lan.as_ref().map(|a| a.nonce()),
            Self::P2pHost(_) | Self::P2pClient(_) | Self::PublicWs(_) | Self::Citra { .. } => None,
        }
    }

    fn is_host(&self) -> bool {
        match self {
            Self::Direct { server, .. } => server.is_some(),
            Self::P2pHost(_) => true,
            Self::PublicWs(conn) => conn.is_host(),
            Self::P2pClient(_) | Self::Citra { .. } => false,
        }
    }

    fn mac(&self) -> zakuro_core::room::Mac {
        match self {
            Self::Direct { conn, .. } => conn.mac(),
            Self::P2pHost(host) => host.mac(),
            Self::P2pClient(client) => client.mac(),
            Self::PublicWs(conn) => conn.mac(),
            Self::Citra { conn, .. } => conn.mac(),
        }
    }

    fn kick_member(&self, mac: zakuro_core::room::Mac, ban: bool) -> bool {
        match self {
            Self::Direct { conn, server: Some(server), .. } => {
                if mac == conn.mac() {
                    return false;
                }
                server.kick_member(mac, ban)
            }
            Self::P2pHost(host) => host.kick_member(mac, ban),
            Self::PublicWs(conn) => conn.kick_member(mac, ban),
            Self::Direct { server: None, .. } | Self::P2pClient(_) | Self::Citra { .. } => false,
        }
    }

    fn disconnect_reason(&self) -> Option<String> {
        match self {
            Self::Direct { conn, .. } => conn.disconnect_reason(),
            Self::P2pClient(client) => client.disconnect_reason(),
            Self::PublicWs(conn) => conn.disconnect_reason(),
            Self::P2pHost(_) | Self::Citra { .. } => None,
        }
    }

    fn transport_label(&self) -> &'static str {
        match self {
            Self::Direct { lan: Some(_), .. } => "LAN Host",
            Self::Direct { .. } => "LAN / TCP",
            Self::P2pHost(host) if host.is_relay_only() => "P2P Relay",
            Self::P2pClient(client) if client.is_relay_only() => "P2P Relay",
            Self::P2pHost(_) | Self::P2pClient(_) => "P2P Invite",
            Self::PublicWs(conn) if conn.is_unlisted() => "Private Relay",
            Self::PublicWs(_) => "Public Cloud",
            Self::Citra { .. } => "Azahar / Citra",
        }
    }

    fn chat_lines(&self) -> Vec<String> {
        match self {
            Self::PublicWs(conn) => conn.chat_lines(),
            Self::Citra { conn, .. } => conn.chat_lines(),
            _ => Vec::new(),
        }
    }

    fn supports_chat(&self) -> bool {
        matches!(self, Self::PublicWs(_) | Self::Citra { .. })
    }

    fn send_chat(&self, message: &str) {
        match self {
            Self::PublicWs(conn) => conn.send_chat(message),
            Self::Citra { conn, .. } => conn.send_chat(message),
            _ => {}
        }
    }

    fn update_advertiser(&self, game_name: &str) {
        if let Self::Direct { conn, lan: Some(adv), .. } = self {
            adv.update_state(conn.members().len().max(1), game_name);
        }
    }
}

struct App {
    options: cli::Options,
    settings: Settings,
    linked: Option<Linked>,
    kiu_mode: bool,
    kiu_launcher: KiuLauncher,
    data_dir: Option<PathBuf>,
    game: Option<Running>,
    library: Library,
    menus: Menus,
    jobs: Vec<Job>,
    gui: Option<Gui>,
    // backend must be declared (and therefore dropped) before window, Rust
    // drops struct fields in declaration order, and the GL surface's Drop
    // calls eglDestroySurface, which on Wayland does a protocol round-trip
    // against the window's wl_surface.
    backend: Option<Backend>,
    /// Active window (`None` until first `resumed()`).
    window: Option<Window>,
    /// True after Android `suspended()` until next `resumed()` restores Vulkan surface.
    surface_suspended: bool,
    /// Tracks whether the Android soft keyboard (IME) is currently shown for 3DS `swkbd` or egui.
    android_ime_open: bool,
    /// Tracks which egui `TextEdit` ID last opened the Android IME so switching directly
    /// between fields resets the Kotlin `GameTextState` shadow buffer.
    android_ime_focus: Option<egui::Id>,
    /// True after Android reports the IME was dismissed until focus clears or the app resumes.
    android_ime_dismissed: bool,
    /// Last Android screen-orientation code pushed to `UprisingActivity` (`-1` = unset).
    android_orientation_code: i32,
    /// Last Android secondary-display mode code pushed to `UprisingActivity` (`-1` = unset).
    android_secondary_mode_code: i32,
    /// Cached active secondary physical display target (`Some(Bottom/Top)` when dual-screen is active).
    android_secondary_active: Option<Screen>,
    /// Multi-touch battle overlay (Android virtual left stick, Fire+Aim ring, power pills).
    touch_overlay: touch_overlay::TouchOverlay,
    keyboard: Keyboard,
    sprint: input::SprintController,
    last_move_source: MoveSource,
    gamepads: gamepad::Gamepads,
    audio: Option<audio::Audio>,
    /// the window's size, times the console's.
    scale: u32,
    fmv_upscale_active: u8,
    /// how the screens are arranged.
    layout: Screens,
    /// how wide the top screen shows.
    top_shape: settings::TopShape,
    /// the left button is down, and where the pointer is, in window pixels.
    mouse_down: bool,
    /// True while a left-mouse drag began inside the active `UnifiedMenu` card so
    /// sliders, scrollbars, and 3D Idol spin pads stay smoothly captured past the rim.
    touch_drag_captured: bool,
    /// where the pointer was when the right button went down, which tilts
    /// the console while held.
    tilting_from: Option<(f32, f32)>,
    cursor: (f32, f32),
    /// whether the mouse pointer is currently inside the window (avoids grabbing cursor
    /// for windowed gamepad players when moving the mouse outside the window).
    cursor_inside: bool,
    /// cached OS cursor visibility state passed to `window.set_cursor_visible`.
    cursor_visible: bool,
    /// true when active mouse aim requested a cursor grab while the pointer was
    /// outside the window or the grab call failed, so we re-assert the grab on
    /// `CursorEntered` / click (prevents Wayland/X11/Windows focus-return drops).
    cursor_grab_pending: bool,
    /// whether recent gamepad input hid the cursor outside battle (cleared on mouse movement/clicks).
    gamepad_hid_cursor: bool,
    /// whether the last active input device was a gamepad (vs keyboard & mouse) for Auto dynamic button prompts.
    last_prompt_gamepad: bool,
    /// last dynamic prompt glyph set applied to the running game's `SharedFont`.
    last_applied_prompts: Option<zakuro_core::services::shared_font::PromptGlyphSet>,
    has_cursor: bool,
    /// Mouse hover state tracker for KIU's native menus (Pause, Dialogs, Frontend).
    menu_hover: input::MenuHoverTracker,
    /// the gyro's pointer over the game's menus (Controller > Gyro pointer in menus).
    gyro_pointer: gyro_pointer::GyroPointer,
    /// the gyro pointer may act: set each frame for the next (a game menu, the setting on).
    gyro_pointer_on: bool,
    /// Suppresses gyro-pointer `ZR` tap until released after pointer wake, entering menus,
    /// or transitioning between menu layouts so a held trigger never auto-clicks a new screen.
    gyro_pointer_tap_blocked: bool,
    /// Queued touch pulse `(bx, by, unpause_delay, hold_frames)` triggered by Practice Range
    /// Pause-menu `Lobby Players` / `Lobby Options` buttons.
    practice_touch_pulse: Option<(u16, u16, u8, u8)>,
    /// Last timestamp a raw relative `DeviceEvent::MouseMotion` arrived; used to distinguish
    /// regular mice from absolute pointing devices (Wii Remote IR / DolphinBar, `xwiimote`,
    /// Steam Input Mouse Region, lightguns, tablets) that only emit `WindowEvent::CursorMoved`.
    last_relative_motion: Option<Instant>,
    /// True when the active pointing device is an absolute pointer (do not lock cursor grab
    /// so X11/Wayland/Gamescope keep delivering `CursorMoved` events across the screen).
    absolute_pointer_aim: bool,
    /// Consecutive `CursorMoved` events observed without any `DeviceEvent::MouseMotion`,
    /// debouncing `absolute_pointer_aim` so normal mice re-entering a window do not
    /// unlock the cursor grab on the first 1-2 events.
    abs_pointer_streak: u8,
    /// Target client-space physical coordinates of an in-flight `set_cursor_position`
    /// center-warp (used on Windows for Precision Touchpad / `CursorMoved`-only infinite look).
    pending_cursor_warp: Option<(f32, f32)>,
    /// Last time the Windows cursor lock was verified alive during active battle aim.
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    last_grab_check: Instant,
    /// true when the player manually turned mouse aim off with `1` until `2`/`3` or mode change.
    manual_aim_off: bool,
    /// frames in a row merged KBM+gamepad aim deltas sat untaken in `host_mailbox`.
    aim_untaken: u8,
    last_title_update: Instant,
    /// when the last frame was emulated, to tell hitches from the frames' spacing.
    last_emulated: Option<Instant>,
    /// when the next frame is due. frames run to a schedule rather than one
    /// after another, so that a slow one is made up by those after it and
    /// the sound, made as the console runs, keeps up.
    next_frame: Instant,
    /// when the next presented frame is due when `fps_limit` differs from 60 FPS.
    next_present: Instant,
    /// timestamp of the most recent `coupled_60` present, used to keep `real`
    /// spaced apart from a slightly-late `between` frame in sleep-before-present mode.
    last_coupled_present: Option<Instant>,
    /// adaptive weak-hardware guard that temporarily suspends frame interpolation
    /// when GPU load causes sustained emulation slowdown (never mutates user settings).
    interp_load_guard: InterpLoadGuard,
    /// the title textures are being dumped for, while the setting is on.
    texture_dump_for: Option<u64>,
    /// the bindings in effect: Ground's, or in an Air Battle Ground's with Flight's actions.
    live_keys: Keys,
    live_pad: PadButtons,
    /// whether `live_keys` / `live_pad` are the Air Battle ones.
    bindings_flying: bool,
    /// the in-game button prompts need rebuilding for new live bindings.
    prompts_stale: bool,
    /// cached current monitor refresh rate in millihertz (updated on window creation/move/resize).
    monitor_refresh_mhz: Option<u32>,
    /// frames in a row not shown while catching up.
    skipped: u32,
    /// frames shown since the title was last updated.
    shown: u32,
    /// most recently measured display presentation rate (FPS) for the FPS overlay.
    shown_fps: f32,
    /// last observed arbitrary-t replay tape epoch from `System::replay_epoch()`.
    replay_epoch: u64,
    /// phase-locked start instant of the active 30 Hz replay interval (`t = 0.0`).
    replay_start: Instant,
    /// `(epoch, t)` of the most recent `prepare_replay(t)` GPU submit so Uncapped
    /// presentation does not flood the GPU queue with identical `t` replays.
    last_replay_rendered: Option<(u64, f32)>,
    /// the pixels last handed to the Vulkan presenter for the top and bottom
    /// screens, kept so the same picture is not copied up to the GPU again
    /// at every presentation between two frames.
    uploaded_screens: [Option<std::sync::Arc<Vec<u8>>>; 2],
    /// how long emulating and showing frames took since the title was last
    /// updated, for the frame rate's log.
    spent: Spent,
    /// stopped with F1, without the menu.
    paused: bool,
    /// what to undo when the window gets the focus back.
    away: Away,
    /// Tab is held down, for fast forward.
    fast_forward_key: bool,
    /// the window has the keyboard, so mouse aim may take the pointer.
    focused: bool,
    /// the game runs as fast as it can, its sound left out.
    fast_forwarding: bool,
    /// when fast forward shows its next frame, on a grid at the console's
    /// frame rate.
    next_shown: Instant,
    stop: bool,
    /// what the running game's cameras were given to see, to give them
    /// another only when the settings change it.
    camera: Option<(CameraSource, Option<PathBuf>)>,
    /// Cached HUD combat-mode state (`Some(true)` = Air Combat, `Some(false)` = Ground Combat)
    /// so `zakuro_gpu::set_hud_config` switches live on Air <-> Ground transitions.
    last_hud_flying: Option<bool>,
    /// Active multiplayer room backend (Direct/LAN TCP, Iroh P2P, or Citra/Azahar ENet).
    room: Option<ActiveRoom>,
    /// Stable per-session Iroh client identity key so room bans hold across reconnects.
    p2p_client_key: p2p::ClientKey,
    /// Pending background room host/join worker so connecting never stalls UI/audio.
    room_connecting: Option<std::sync::mpsc::Receiver<Result<ActiveRoom, String>>>,
    room_has_password: bool,
    /// Pending background fetch of IP-protected Cloudflare Durable Object public rooms.
    ws_public_rooms_rx:
        Option<std::sync::mpsc::Receiver<Result<Vec<ws_room::WsPublicRoom>, String>>>,
    /// Pending background fetch of the legacy Citra/Azahar public rooms directory.
    public_rooms_rx: Option<std::sync::mpsc::Receiver<Result<Vec<lobby_directory::PublicRoom>, String>>>,
    /// Active LAN discovery listener while the Multiplayer dialog is open.
    lan_browser: Option<lan_discovery::LanBrowser>,
    /// Download Play as a guest, while in a room with no game running.
    dlp_guest: Option<zakuro_core::download_play::Guest>,
    /// what the game is doing, on the player's Discord profile.
    presence: discord::Presence,
    /// keeps the display awake while focused with recent gamepad activity.
    screen_awake: screen_awake::ScreenAwake,
    /// the player's own copy of the child joined for, played in place of
    /// one sent.
    dlp_own: Option<PathBuf>,
    /// the network the next game joins as it starts, the host's of a
    /// Download Play child.
    wireless_reboot: Option<[u8; 16]>,
    /// the window was maximized when it went full screen, which leaving
    /// full screen brings back.
    maximized_before_full_screen: bool,
    /// the layout or the scale changed while the window was full screen,
    /// which kept its size, so leaving full screen fits the window to them.
    resize_after_full_screen: bool,
    /// window mode currently applied to the active `winit::Window`.
    active_window_mode: WindowMode,
    /// preferred fullscreen-like mode (`Borderless` or `Fullscreen`) toggled by F11 / Alt+Enter.
    last_fullscreen_mode: WindowMode,
    /// last non-maximized windowed physical size so returning from fullscreen restores cleanly.
    saved_windowed_size: Option<winit::dpi::PhysicalSize<u32>>,
    /// last windowed outer position before entering fullscreen / borderless.
    saved_windowed_pos: Option<winit::dpi::PhysicalPosition<i32>>,
    /// target windowed geometry + expiry deadline requested when leaving fullscreen/borderless
    /// (guards against asynchronous Wayland `0x0`/`2x1` collapses and Windows/Wine/WM fullscreen-exit
    /// bounces back to monitor dimensions overwriting `saved_windowed_size`).
    pending_windowed_restore: Option<PendingWindowedRestore>,
    /// active keyboard modifiers (for Alt+Enter / Cmd+Ctrl+F fullscreen).
    modifiers: ModifiersState,
    /// true on first launch before hardware-aware KIU quality defaults have been selected.
    fresh_kiu_defaults: bool,
    /// Top-level keys present in `settings.toml` before startup (captured before
    /// `console_id` or first-run writes touch disk) so hardware auto-defaults never
    /// mistake our own initial `settings.save()` for user-preconfigured values.
    preconfigured_keys: std::collections::HashSet<String>,
    /// Optional embedded icon image bytes (JPG/PNG/ICO) for the desktop window.
    window_icon: Option<&'static [u8]>,
    /// Active (non-blocking) or deferred native OS file/folder dialog.
    pending_dialog: Option<PendingFileDialog>,
    /// GitHub Releases desktop auto-updater.
    updater: updater::Updater,
    /// Active storage paths and Portable / Local mode metadata.
    storage: storage::StoragePaths,
    /// True on a brand-new Standard first-run setup screen before any ROM is imported
    /// so toggling Portable / Local mode writes 0 bytes to AppData.
    defer_first_run_writes: bool,
    /// True once `report::to_file` & `bring_saves` have been initialized for the active `data_dir`.
    log_file_opened: bool,
    /// Running background storage mode migration job, if any.
    storage_migration: Option<storage::StorageMigrationJob>,
    /// Background size scan for the current folder when opening the switch confirmation panel.
    storage_size_rx: Option<std::sync::mpsc::Receiver<Option<u64>>>,
    /// Background size scan for leftover Standard AppData/System folder when in Portable mode.
    storage_leftover_rx: Option<std::sync::mpsc::Receiver<Option<u64>>>,
    /// Background worker for standalone leftover Standard folder cleanup.
    storage_leftover_cleanup_rx: Option<std::sync::mpsc::Receiver<Result<storage::CleanupReport, String>>>,
    /// Full controller menu navigation state machine for Pause & Settings UI.
    pad_nav: pad_nav::PadNavigator,
    /// Tracks whether any pause/settings/sub-window overlay was open on the previous tick
    /// so `clear_pad_nav` runs only on overlay close transitions (not every frame over `Keyboard`).
    overlay_was_open: bool,
    /// Cached real/ROM-extracted HUD preview sprites for the interactive HUD Layout Designer.
    hud_preview: hud_preview::HudPreviewCache,
    hud_preview_extract_rx: Option<std::sync::mpsc::Receiver<PathBuf>>,
    hud_preview_extracted_rom: Option<PathBuf>,
    /// ROM-extracted Kid Icarus: Uprising UI sound effects (button click, confirm, back, scrollbar).
    ui_sfx_bank: ui_sfx::UiSfxBank,
    ui_sfx_extract_rx: Option<std::sync::mpsc::Receiver<ui_sfx::UiSfxBank>>,
    ui_sfx_loaded_rom: Option<PathBuf>,
    #[cfg(not(target_os = "horizon"))]
    ach_portrait_extract_rx: Option<std::sync::mpsc::Receiver<PathBuf>>,
    #[cfg(not(target_os = "horizon"))]
    ach_portrait_extracted_rom: Option<PathBuf>,
    /// Debounce deadline for saving `land_camera_distance` after scroll-wheel zoom adjustments.
    zoom_save_deadline: Option<Instant>,
}

struct PendingWindowedRestore {
    target: winit::dpi::Size,
    pos: Option<winit::dpi::PhysicalPosition<i32>>,
    until: Instant,
    retries_left: u8,
}

enum PendingDialogKind {
    ImportSaveFiles,
    ImportSaveFolder,
    ExportSave,
    ExportSettingsPreset(settings::PresetExportScope),
    ImportSettingsPreset,
    ImportModArchive,
    ImportModFolder,
    ImportVoicePack,
    SelectKiuRom,
    ChangeRom,
    ChooseFolder,
    ChooseCameraPicture,
    ChooseBackground,
    ChooseFont,
}

enum DialogMode {
    PickFile,
    PickFiles,
    PickFolder,
    SaveFile,
}

enum DialogOutcome {
    File(Option<PathBuf>),
    Files(Option<Vec<PathBuf>>),
}

enum PendingFileDialog {
    /// Background worker running the native picker (Linux xdg-portal / Windows IFileDialog)
    /// so the winit event loop never freezes or misses Wayland compositor pings.
    #[cfg(not(any(target_os = "macos", target_os = "android")))]
    Worker {
        kind: PendingDialogKind,
        rx: std::sync::mpsc::Receiver<DialogOutcome>,
    },
    /// Deferred main-thread modal picker on macOS (executed in `step()` outside `RedrawRequested`).
    #[cfg(target_os = "macos")]
    Deferred {
        kind: PendingDialogKind,
        dialog: rfd::FileDialog,
        mode: DialogMode,
    },
    /// Android Storage Access Framework activity picker coordinated via JNI.
    #[cfg(target_os = "android")]
    AndroidSaf {
        kind: PendingDialogKind,
        request_id: i32,
    },
}

/// Clamps an anisotropy limit to the highest discrete level supported by the UI (`1, 2, 4, 8, 16`).
fn snap_anisotropy(limit: u32) -> u32 {
    for level in [16u32, 8, 4, 2, 1] {
        if limit >= level {
            return level;
        }
    }
    1
}

const NVIDIA_VENDOR_ID: u32 = 0x10DE;

/// Returns whether Native 60 FPS should default on for this hardware profile:
/// enabled on NVIDIA GPUs across all platforms and on macOS (non-software).
fn default_native_60fps_for_gpu(profile: &zakuro_gpu::GpuProfile, is_macos: bool) -> bool {
    if profile.tier == zakuro_gpu::GpuTier::Software {
        return false;
    }
    let lower = profile.name.to_ascii_lowercase();
    let is_nvidia = profile.vendor_id == NVIDIA_VENDOR_ID
        || lower.contains("nvidia")
        || lower.contains("geforce")
        || lower.contains("quadro")
        || lower.contains("rtx")
        || lower.contains("gtx");
    is_nvidia || is_macos
}

/// Selects safe, hardware-appropriate first-launch KIU quality defaults from the active
/// GPU profile, physical monitor height, and logical monitor height.
fn apply_hardware_kiu_defaults(
    settings: &mut Settings,
    profile: &zakuro_gpu::GpuProfile,
    monitor_height_px: Option<u32>,
    monitor_logical_height: Option<u32>,
) {
    apply_hardware_kiu_defaults_for_platform(
        settings,
        profile,
        monitor_height_px,
        monitor_logical_height,
        cfg!(target_os = "macos"),
    );
}

fn apply_hardware_kiu_defaults_for_platform(
    settings: &mut Settings,
    profile: &zakuro_gpu::GpuProfile,
    monitor_height_px: Option<u32>,
    monitor_logical_height: Option<u32>,
    is_macos: bool,
) {
    let display_scale = monitor_height_px.map(|h| h.div_ceil(240).clamp(2, 9)).unwrap_or(4);
    let window_scale = monitor_logical_height
        .map(|h| ((h * 3) / 4 / 240).clamp(3, 6))
        .unwrap_or(3);
    settings.layout = Screens::Auto;
    settings.scale = window_scale;
    settings.show_controls = false;
    settings.native_60fps = default_native_60fps_for_gpu(profile, is_macos);
    let lower = profile.name.to_ascii_lowercase();
    let is_mobile_gpu = cfg!(target_os = "android")
        || lower.contains("adreno")
        || lower.contains("mali")
        || lower.contains("xclipse")
        || lower.contains("powervr");
    if is_mobile_gpu {
        // Entry-level / 2-core mobile GPUs (e.g. Mali-G57 MC2, Mali-G52, PowerVR, Adreno 61x)
        // or devices forced onto Vulkan's compatibility fallback path saturate fillrate at
        // 2x + 4x AF; start them at native 1x + 1x AF so battles stay smooth out of the box.
        let low_tier_mobile = profile.compat.using_compat_fallback
            || profile.compat.using_descriptor_pool_fallback
            || lower.contains("mali-g5")
            || lower.contains("mali-g3")
            || lower.contains("mali-t")
            || lower.contains("powervr")
            || lower.contains("adreno (tm) 61")
            || lower.contains("adreno 61");
        settings.resolution = if low_tier_mobile { 1 } else { 2 };
        settings.anisotropy = if low_tier_mobile {
            1
        } else {
            snap_anisotropy(profile.max_anisotropy.min(4))
        };
        settings.frame_interpolation = false;
        return;
    }
    match profile.tier {
        zakuro_gpu::GpuTier::Discrete if profile.device_local_mb >= 8192 => {
            // Cap first-launch auto-resolution at 6x (1440p) even on 4K displays so
            // high-VRAM GPUs stay well within headroom out of the box; players can still
            // raise the internal resolution slider up to 9x/16x in Settings -> Graphics.
            settings.resolution = display_scale.clamp(4, 6);
            settings.anisotropy = snap_anisotropy(profile.max_anisotropy.min(16));
            settings.frame_interpolation = true;
        }
        zakuro_gpu::GpuTier::Discrete if profile.device_local_mb >= 4096 => {
            settings.resolution = display_scale.clamp(4, 6);
            settings.anisotropy = snap_anisotropy(profile.max_anisotropy.min(16));
            settings.frame_interpolation = true;
        }
        zakuro_gpu::GpuTier::Discrete => {
            settings.resolution = display_scale.clamp(2, 4);
            settings.anisotropy = snap_anisotropy(profile.max_anisotropy.min(8));
            settings.frame_interpolation = true;
        }
        zakuro_gpu::GpuTier::Integrated if profile.device_local_mb >= 8192 => {
            // Only scale high-RAM integrated GPUs above 3x on known high-throughput
            // unified-memory / modern iGPUs. 32 GB Windows laptops with older Vega or
            // Intel UHD iGPUs frequently expose >=8 GiB of shared memory as DEVICE_LOCAL
            // via WDDM, and pushing them to 5x-6x + 16x AF makes them fillrate-bound.
            let lower = profile.name.to_ascii_lowercase();
            let is_apple_silicon = lower.contains("apple m");
            let base_apple_silicon = is_apple_silicon
                && !lower.contains("pro")
                && !lower.contains("max")
                && !lower.contains("ultra");
            let high_end_igpu = (is_apple_silicon && !base_apple_silicon)
                || lower.contains("780m")
                || lower.contains("880m")
                || lower.contains("890m")
                || lower.contains("8050s")
                || lower.contains("8060s")
                || lower.contains("intel(r) arc")
                || lower.contains("intel arc");
            let mid_igpu = lower.contains("680m")
                || lower.contains("760m")
                || lower.contains("740m")
                || lower.contains("660m");
            if high_end_igpu {
                settings.resolution = display_scale.clamp(3, 6);
                settings.anisotropy = snap_anisotropy(profile.max_anisotropy.min(16));
                settings.frame_interpolation = true;
            } else if base_apple_silicon {
                // Base Apple M1-M4 over MoltenVK (CPU vertex shading + Retina swapchain)
                // stay much smoother at 3x (720p) with 60 fps interpolation than 4x.
                settings.resolution = display_scale.clamp(2, 3);
                settings.anisotropy = snap_anisotropy(profile.max_anisotropy.min(8));
                settings.frame_interpolation = true;
            } else if mid_igpu {
                settings.resolution = display_scale.clamp(3, 4);
                settings.anisotropy = snap_anisotropy(profile.max_anisotropy.min(8));
                settings.frame_interpolation = true;
            } else {
                settings.resolution = display_scale.clamp(2, 3);
                settings.anisotropy = snap_anisotropy(profile.max_anisotropy.min(8));
                settings.frame_interpolation = true;
            }
        }
        zakuro_gpu::GpuTier::Integrated => {
            settings.resolution = display_scale.clamp(2, 3);
            settings.anisotropy = snap_anisotropy(profile.max_anisotropy.min(8));
            settings.frame_interpolation = profile.device_local_mb >= 512;
        }
        zakuro_gpu::GpuTier::Software => {
            settings.resolution = 2;
            settings.anisotropy = 1;
            settings.frame_interpolation = false;
        }
    }
}

/// how long each step of the loop took, its mean and its longest.
#[derive(Default)]
struct Spent {
    emulating: Times,
    showing: Times,
}

#[derive(Default)]
struct Times {
    total: Duration,
    longest: Duration,
    count: u32,
}

impl Times {
    fn add(&mut self, time: Duration) {
        self.total += time;
        self.longest = self.longest.max(time);
        self.count += 1;
    }
}

impl std::fmt::Display for Times {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mean = self.total.as_secs_f64() * 1e3 / self.count.max(1) as f64;
        write!(f, "{mean:.1} ms, at most {:.1}", self.longest.as_secs_f64() * 1e3)
    }
}

/// one 3DS frame, about 16.71 ms.
const FRAME_TIME: Duration =
    Duration::from_nanos(zakuro_core::CYCLES_PER_FRAME * 1_000_000_000 / zakuro_core::kernel::thread::CPU_CLOCK_HZ);
/// how far behind the schedule may fall before it starts over instead of
/// running fast to catch up, after a pause say.
const CATCH_UP_LIMIT: Duration = Duration::from_millis(200);
/// frames that may go unshown in a row while catching up.
const MAX_SKIPPED: u32 = 4;

/// Target interval between presented frames for a given `FpsLimit`, or `None`
/// when running uncapped during gameplay.
fn present_interval_for(limit: FpsLimit, playing: bool) -> Option<Duration> {
    match limit {
        FpsLimit::Fps30 => Some(FRAME_TIME * 2),
        FpsLimit::Fps60 => Some(FRAME_TIME),
        FpsLimit::Uncapped => {
            if playing {
                None
            } else {
                // Keep menus and setup responsive at 120 Hz without pinning CPU at 100% while idle.
                Some(Duration::from_nanos(1_000_000_000 / 120))
            }
        }
        other => other.hz().map(|hz| Duration::from_nanos(1_000_000_000 / hz as u64)),
    }
}

/// Whether GPU 3D frame interpolation should be enabled for the given settings
/// and live native-60 Hz simulation state.
///
/// - At `30 FPS`, interpolation is always off.
/// - At `60 FPS`, native 60 Hz gameplay simulation already produces 60 unique
///   frames/sec with 0-frame latency, so GPU interpolation is only active when
///   native 60 Hz is inactive (e.g. Together Mode 30 FPS fallback or disabled).
/// - Above `60 FPS` (`90..=240`, `Uncapped`), GPU arbitrary-`t` replay
///   interpolation runs on top of either 30 Hz (2-VBlank span) or native 60 Hz
///   (1-VBlank span) gameplay whenever `frame_interpolation` is enabled.
fn wants_gpu_interpolation(
    frame_interpolation: bool,
    fps_limit: FpsLimit,
    native_60fps_active: bool,
) -> bool {
    match fps_limit {
        FpsLimit::Fps30 => false,
        FpsLimit::Fps60 => frame_interpolation && !native_60fps_active,
        _ => frame_interpolation,
    }
}

/// Sleeps until `deadline`, using a hybrid coarse-sleep + short spin tail during
/// active gameplay (both 60 FPS and high-FPS) so OS timer jitter does not introduce
/// micro-stutter into interpolated frame cadence.
fn sleep_until_precise(deadline: Instant, precise: bool) {
    let now = Instant::now();
    if now >= deadline {
        return;
    }
    let remaining = deadline - now;
    if precise {
        const SPIN_HEADROOM: Duration = if cfg!(windows) {
            Duration::from_micros(2500)
        } else {
            Duration::from_micros(1500)
        };
        if remaining > SPIN_HEADROOM {
            std::thread::sleep(remaining - SPIN_HEADROOM);
        }
        while Instant::now() < deadline {
            std::hint::spin_loop();
        }
    } else {
        std::thread::sleep(remaining);
    }
}

/// the window's rectangles no screen covers, beside, above and below each
/// screen as far as the next screen or the window's edge, in window pixels, as
/// [x0, y0, x1, y1].
fn free_regions(width: f32, height: f32, screens: &[Viewport]) -> Vec<[f32; 4]> {
    let mut free = Vec::new();
    for s in screens {
        let (x0, y0, x1, y1) = (s.x, s.y, s.x + s.width, s.y + s.height);
        let in_rows = |o: &&Viewport| o.y < y1 && o.y + o.height > y0;
        let in_columns = |o: &&Viewport| o.x < x1 && o.x + o.width > x0;
        let left = screens.iter().filter(in_rows).map(|o| o.x + o.width).filter(|&e| e <= x0).fold(0.0, f32::max);
        let right = screens.iter().filter(in_rows).map(|o| o.x).filter(|&e| e >= x1).fold(width, f32::min);
        let above = screens.iter().filter(in_columns).map(|o| o.y + o.height).filter(|&e| e <= y0).fold(0.0, f32::max);
        let below = screens.iter().filter(in_columns).map(|o| o.y).filter(|&e| e >= y1).fold(height, f32::min);
        free.extend([[left, y0, x0, y1], [x1, y0, right, y1], [x0, above, x1, y0], [x0, y1, x1, below]]);
    }
    free.retain(|[x0, y0, x1, y1]| x1 - x0 >= 1.0 && y1 - y0 >= 1.0);
    free
}

/// whether a frame goes unshown, the game running behind the schedule with
/// a presenter that waits for the display, and fewer than MAX_SKIPPED
/// unshown before it.
fn skips_showing(playing: bool, behind: bool, waits: bool, skipped: u32) -> bool {
    playing && behind && waits && skipped < MAX_SKIPPED
}

/// Returns whether `coupled_60` should treat the current frame as behind schedule.
///
/// With 60 Hz frame interpolation active, a 30 fps title naturally splits its
/// 2-VBlank (~33.43 ms) budget into a heavy even VBlank (~18-22 ms, which carries
/// the `t = 0.5` `between` frame) and a light odd VBlank (~5-13 ms). Allowing one
/// `FRAME_TIME` of odd/even pair slack prevents FIFO VSync (`waits == true`, e.g.
/// Gamescope/Wayland) from dropping every `t = 0.5` frame while still catching
/// genuine multi-frame lag (`> 2 * FRAME_TIME` from the scheduled start).
fn coupled_60_behind(now: Instant, next_frame: Instant, interpolating: bool, showing_between: bool) -> bool {
    let slack = if interpolating || showing_between {
        FRAME_TIME
    } else {
        Duration::ZERO
    };
    now > next_frame + slack
}

/// Returns whether `coupled_60` should pace to `next_frame` *before* calling
/// `present()`. Non-blocking presenters (`MAILBOX` / `IMMEDIATE`, `waits == false`)
/// overwrite queued images instead of holding them until VSync; presenting right
/// after `emulate()` exposes the asymmetric even/odd 30 Hz work split
/// (`T_even ~ 5-14 ms` vs `T_odd ~ 0.5 ms`), causing `present(real)` to land
/// `< 16.67 ms` after `present(between)` and overwrite the interpolated `t = 0.5`
/// frame in `MAILBOX` for seconds at a time on 60 Hz displays (and adding judder
/// Only skip sleeping before present when a blocking `FIFO` presenter (`waits == true`)
/// is running on a ~60 Hz display (`<= 61_000 mHz`). On higher-refresh FIFO displays
/// (90/120/144/165/240 Hz), unknown refresh rates (e.g. Wayland without monitor
/// metadata), or non-blocking `MAILBOX`/`IMMEDIATE` presenters (`!waits`), sleep until
/// the scheduled frame tick before presenting so `between` and `real` stay evenly
/// spaced at ~16.67 ms instead of exhibiting 1:3 judder or overwriting `between`.
#[inline]
fn coupled_60_sleep_before_present(waits: bool, refresh_millihertz: Option<u32>) -> bool {
    !waits || !refresh_millihertz.is_some_and(|mhz| mhz <= 61_000)
}

/// Computes the sleep target before presenting in `coupled_60` sleep-before-present
/// mode. In non-blocking `MAILBOX`/`IMMEDIATE`/`FIFO_LATEST_READY` mode (`!waits`),
/// ONLY when 60 FPS frame interpolation is active and we are about to present the fast
/// odd-VBlank `real` frame (`interpolating && !showing_between`), guards against a
/// slightly-late even-VBlank `between` frame (`T_even > FRAME_TIME`) being crushed
/// inside the same scanout window by enforcing a 14 ms floor (`prev + MIN_COUPLED_GAP`).
///
/// Leaving `MIN_COUPLED_GAP` at 14 ms (instead of a full `FRAME_TIME`) and restricting
/// it to `interpolating && !showing_between` keeps 2.7 ms of per-pair catch-up headroom
/// so slight even-VBlank overshoots recover within the 33.43 ms 2-VBlank window without
/// ratcheting behind `next_frame` or starving audio on menus / mid-range GPUs.
/// Blocking `FIFO` (`waits == true`) queues frames strictly in order and never
/// overwrites `between`, so it returns `next_frame` directly without stretching cadence.
#[inline]
fn coupled_60_present_target(
    next_frame: Instant,
    last_present: Option<Instant>,
    playing: bool,
    waits: bool,
    interpolating: bool,
    showing_between: bool,
) -> Instant {
    const MIN_COUPLED_GAP: Duration = Duration::from_millis(14);
    if playing && !waits && interpolating && !showing_between {
        if let Some(prev) = last_present {
            return next_frame.max(prev + MIN_COUPLED_GAP);
        }
    }
    next_frame
}

/// Advances a periodic presentation deadline (`next_present`) strictly past `now`
/// in whole multiples of `iv` while enforcing at least `iv / 2` start-to-start
/// spacing (`start + iv / 2`), so it is never left in the past (preventing
/// double-present bursts) and a delayed present cannot create a `< iv / 2`
/// sawtooth without penalizing fast steady-state high-Hz presents (e.g. 240 Hz).
#[inline]
fn advance_present_deadline(prev: Instant, start: Instant, now: Instant, iv: Duration) -> Instant {
    let min_next = (start + iv / 2).max(now);
    let next = prev + iv;
    if next >= min_next && next > now {
        return next;
    }
    let iv_ns = iv.as_nanos().max(1);
    let behind_ns = now.saturating_duration_since(prev).as_nanos();
    let steps = (behind_ns / iv_ns) + 1;
    let delta_ns = steps.saturating_mul(iv_ns).min(u64::MAX as u128) as u64;
    let advanced = prev + Duration::from_nanos(delta_ns);
    let target = advanced.max(min_next);
    if target > now { target } else { now + iv }
}

/// Evaluates whether `coupled_60` should skip presenting this frame and updates
/// `next_frame` so genuine lag re-anchors cleanly without drifting, piling up
/// debt across subsequent odd/even 60 Hz pairs, or bursting back-to-back
/// presents into `MAILBOX` after a hitch.
fn step_coupled_60_pacing(
    now: Instant,
    next_frame: &mut Instant,
    playing: bool,
    waits: bool,
    skipped: u32,
    interpolating: bool,
    showing_between: bool,
) -> bool {
    *next_frame += FRAME_TIME;
    let behind = coupled_60_behind(now, *next_frame, interpolating, showing_between);
    let unshown = skips_showing(playing, behind, waits, skipped);
    let reanchor = if waits {
        (interpolating || showing_between) && behind
    } else {
        now > *next_frame + FRAME_TIME
    };
    if playing && reanchor {
        *next_frame = now;
    }
    unshown
}

/// Adaptive multiplayer-only safety net that prevents 60+ FPS frame interpolation
/// (which doubles 3D draw workload) from dragging emulation below 100% real-time
/// speed on weak or thermally throttled GPUs while in a multiplayer room.
///
/// Single-player is never affected. Fed once per ~0.5 s telemetry tick; a single
/// shader-compile hitch never trips it, only sustained slowdown (multiple
/// consecutive 0.5 s windows with audio underruns or `< 52` emulated VBlanks/s)
/// pauses interpolation temporarily with exponential cooldown backoff
/// (15 s -> 45 s -> 120 s). Leaving the room, changing resolution, or toggling
/// interpolation resets the guard immediately.
#[derive(Debug, Default)]
struct InterpLoadGuard {
    slow_streak: u8,
    heavy_streak: u8,
    throttled_until: Option<Instant>,
    last_resumed: Option<Instant>,
    backoff_tier: u8,
}

impl InterpLoadGuard {
    const COOLDOWN_SECS: [u64; 3] = [15, 45, 120];
    const QUICK_RELAPSE_WINDOW: Duration = Duration::from_secs(10);

    fn reset(&mut self) {
        self.slow_streak = 0;
        self.heavy_streak = 0;
        self.throttled_until = None;
        self.last_resumed = None;
        self.backoff_tier = 0;
    }

    fn is_throttled(&self, now: Instant) -> bool {
        self.throttled_until.is_some_and(|until| now < until)
    }

    /// Updates overload tracking from a ~0.5 s telemetry window. Returns
    /// `Some(cooldown_secs)` on the exact transition into throttled mode.
    fn record_sample(
        &mut self,
        now: Instant,
        playing: bool,
        interpolating: bool,
        underruns: u64,
        emu_fps: Option<f32>,
    ) -> Option<u64> {
        if !playing {
            self.slow_streak = 0;
            self.heavy_streak = 0;
            return None;
        }
        if let Some(until) = self.throttled_until {
            if now < until {
                return None;
            }
            self.throttled_until = None;
            self.last_resumed = Some(now);
            self.slow_streak = 0;
            self.heavy_streak = 0;
        }
        if !interpolating {
            self.slow_streak = 0;
            self.heavy_streak = 0;
            return None;
        }
        let slow_fps = emu_fps.is_some_and(|fps| fps > 1.0 && fps < 52.0);
        let heavy_fps = emu_fps.is_some_and(|fps| fps > 1.0 && fps < 45.0);
        let is_slow = underruns >= 2 || slow_fps;
        let is_heavy = underruns >= 4 || heavy_fps;

        if is_slow {
            self.slow_streak = self.slow_streak.saturating_add(1);
        } else {
            self.slow_streak = 0;
            if self
                .last_resumed
                .is_some_and(|resumed| now.saturating_duration_since(resumed) > Self::QUICK_RELAPSE_WINDOW)
            {
                self.backoff_tier = 0;
                self.last_resumed = None;
            }
        }
        if is_heavy {
            self.heavy_streak = self.heavy_streak.saturating_add(1);
        } else {
            self.heavy_streak = 0;
        }

        if self.slow_streak >= 3 || self.heavy_streak >= 2 {
            let quick_relapse = self
                .last_resumed
                .is_some_and(|resumed| now.saturating_duration_since(resumed) <= Self::QUICK_RELAPSE_WINDOW);
            if quick_relapse {
                self.backoff_tier = (self.backoff_tier + 1).min((Self::COOLDOWN_SECS.len() - 1) as u8);
            } else {
                self.backoff_tier = 0;
            }
            let secs = Self::COOLDOWN_SECS[self.backoff_tier as usize];
            self.throttled_until = Some(now + Duration::from_secs(secs));
            self.slow_streak = 0;
            self.heavy_streak = 0;
            return Some(secs);
        }
        None
    }
}

/// Whether the emulated 3DS should advance frames on this tick.
///
/// In single-player, opening the Recomp overlay (`Esc` / Settings / Options) or pressing `F1`
/// pauses emulation. While connected to a live multiplayer room (`in_multiplayer`), emulation
/// keeps running continuously (Minecraft-style) so opening menus never makes the player
/// invincible or causes a UDS heartbeat disconnect; gameplay inputs are still blocked while
/// any overlay is open.
fn should_step_emulation(
    game_running: bool,
    paused: bool,
    menu_open: bool,
    settings_open: bool,
    options_open: bool,
    typing: bool,
    in_multiplayer: bool,
) -> bool {
    if !game_running || typing {
        return false;
    }
    if in_multiplayer {
        return true;
    }
    !paused && !menu_open && !settings_open && !options_open
}

/// Whether the OS mouse cursor should be hidden right now.
///
/// Always hidden while mouse aim is engaged, and also hidden (without locking/grabbing
/// the pointer) while a focused gamepad is driving unpaused gameplay with no overlay or
/// KIU pause menu open and no manual aim release (`manual_aim_off`).
#[allow(clippy::too_many_arguments)]
fn should_hide_cursor(
    aiming: bool,
    focused: bool,
    playing_game: bool,
    kiu_paused: bool,
    overlay_open: bool,
    gamepad_active: bool,
    in_battle: bool,
    gamepad_hid_cursor: bool,
    manual_aim_off: bool,
) -> bool {
    if aiming {
        return true;
    }
    if !focused || !playing_game || kiu_paused || overlay_open || manual_aim_off {
        return false;
    }
    gamepad_active && (in_battle || gamepad_hid_cursor)
}

/// the window's title: the game's name and how it runs, which a port made of
/// one game shows alone.
fn window_title(port: bool, game: Option<(&str, &str)>) -> String {
    match game {
        Some((name, status)) if port => format!("{name} - {status}"),
        Some((name, status)) => format!("Zakuro - {name} - {status}"),
        None => "Zakuro".to_owned(),
    }
}

/// Window within which a `WindowEvent::CursorMoved` is treated as paired with a real
/// relative `DeviceEvent::MouseMotion` (preventing double movement on standard mice).
const RELATIVE_MOTION_FRESH: Duration = Duration::from_millis(60);
/// Maximum single-event cursor jump (in physical pixels) accepted as absolute-pointer aim
/// so window focus/resize warps never flick the reticle.
const MAX_ABSOLUTE_POINTER_STEP_PX: f32 = 400.0;
/// Maximum single-packet raw relative `DeviceEvent::MouseMotion` magnitude accepted as
/// genuine relative mouse movement. Rejects non-finite values and stray 0..65535 absolute
/// coordinate leaks from remote streaming / virtual mouse drivers without ever clipping
/// legitimate high-DPI physical mouse flicks.
const MAX_RELATIVE_MOUSE_STEP: f64 = 1500.0;

/// Validates a raw `DeviceEvent::MouseMotion` delta, returning `Some((dx, dy))` only for
/// finite, non-zero relative motion within [`MAX_RELATIVE_MOUSE_STEP`].
fn sanitize_relative_mouse_delta(delta: (f64, f64)) -> Option<(f64, f64)> {
    if !delta.0.is_finite() || !delta.1.is_finite() {
        return None;
    }
    if delta.0 == 0.0 && delta.1 == 0.0 {
        return None;
    }
    if delta.0.hypot(delta.1) > MAX_RELATIVE_MOUSE_STEP {
        return None;
    }
    Some(delta)
}

/// Returns `Some((dx, dy))` when a `CursorMoved` transition came from an absolute pointer
/// (DolphinBar / Wii Remote IR / `xwiimote` / Steam Input Mouse Region / lightgun / tablet)
/// rather than a standard relative mouse whose `DeviceEvent::MouseMotion` already drove aim.
fn absolute_pointer_delta(
    prev: (f32, f32),
    next: (f32, f32),
    has_cursor: bool,
    last_relative_motion: Option<Instant>,
    now: Instant,
) -> Option<(f64, f64)> {
    if !has_cursor {
        return None;
    }
    if last_relative_motion.is_some_and(|t| now.saturating_duration_since(t) < RELATIVE_MOTION_FRESH) {
        return None;
    }
    let dx = next.0 - prev.0;
    let dy = next.1 - prev.1;
    if dx == 0.0 && dy == 0.0 {
        return None;
    }
    if dx.hypot(dy) > MAX_ABSOLUTE_POINTER_STEP_PX {
        return None;
    }
    Some((dx as f64, dy as f64))
}

/// the mouse's raw movement as aim, at a speed, with optional axis inversion.
fn aim_delta(delta: (f64, f64), speed: f32, invert_x: bool, invert_y: bool) -> (f32, f32) {
    let x = if invert_x { -delta.0 } else { delta.0 };
    let y = if invert_y { -delta.1 } else { delta.1 };
    (x as f32 * speed, y as f32 * speed)
}

/// what the window losing the focus leaves to undo when it gets it back: a
/// pause it made, and the mouse aim it let go of.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Away {
    paused: bool,
    aim: Option<AimMode>,
}

/// Consecutive `CursorMoved` events without `DeviceEvent::MouseMotion` required before
/// classifying the active pointer as an absolute device (Wii Remote IR / tablet / Mouse Region)
/// and releasing locked cursor grab. Prevents normal relative mice from unlocking on window re-entry.
const ABSOLUTE_POINTER_STREAK: u8 = 4;

/// Advances the consecutive absolute-pointer streak and returns true once it reaches
/// [`ABSOLUTE_POINTER_STREAK`].
fn bump_absolute_pointer_streak(streak: &mut u8, has_abs_delta: bool) -> bool {
    if has_abs_delta {
        *streak = streak.saturating_add(1);
        *streak >= ABSOLUTE_POINTER_STREAK
    } else {
        *streak = 0;
        false
    }
}

/// Chooses the OS cursor grab mode for active mouse aim.
/// On Windows, even `CursorMoved`-only pointers (e.g. Precision Touchpads) stay `Confined`
/// inside the inset client area and warp back to center so camera turns never hit the window frame.
fn preferred_cursor_grab_mode(aiming: bool, absolute_pointer_aim: bool, is_windows: bool) -> CursorGrabMode {
    if !aiming {
        return CursorGrabMode::None;
    }
    if absolute_pointer_aim {
        if is_windows {
            CursorGrabMode::Confined
        } else {
            CursorGrabMode::None
        }
    } else {
        CursorGrabMode::Locked
    }
}

/// Returns true and consumes `pending` when a `CursorMoved` event matches the client-space
/// coordinates of our own recent `set_cursor_position` center-warp.
fn is_synthetic_cursor_warp(pending: &mut Option<(f32, f32)>, pos: (f32, f32)) -> bool {
    if let Some((wx, wy)) = *pending {
        if (pos.0 - wx).abs() <= 3.0 && (pos.1 - wy).abs() <= 3.0 {
            *pending = None;
            return true;
        }
    }
    false
}

/// pauses only a game the player had not paused, and keeps the aim when the
/// mouse is to be taken back.
fn leave(pause: bool, already_paused: bool, aim: Option<AimMode>, recapture: bool) -> Away {
    Away { paused: pause && !already_paused, aim: aim.filter(|_| recapture) }
}

/// Steps the on-foot Land Battle camera distance scale by ±5% per scroll notch
/// (scroll down zooms out `+0.05`, scroll up zooms in `-0.05`), snapping cleanly
/// to exact 5% increments within `[LAND_CAMERA_DISTANCE_MIN, LAND_CAMERA_DISTANCE_MAX]`.
fn step_land_camera_zoom(current: f32, wheel_dy: f32) -> f32 {
    let base = if current.is_finite() {
        current
    } else {
        1.0
    };
    let delta = if wheel_dy < 0.0 {
        0.05
    } else if wheel_dy > 0.0 {
        -0.05
    } else {
        0.0
    };
    let stepped = ((base + delta) * 20.0).round() / 20.0;
    stepped.clamp(
        kiu_common::LAND_CAMERA_DISTANCE_MIN,
        kiu_common::LAND_CAMERA_DISTANCE_MAX,
    )
}

/// Cycles the on-foot Land Battle camera distance through Default (`100%`),
/// Far (`135%`), and Very Far (`170%`) on a single controller button.
fn cycle_land_camera_zoom(current: f32) -> f32 {
    let base = if current.is_finite() { current } else { 1.0 };
    if base < 1.20 {
        1.35
    } else if base < 1.55 {
        1.70
    } else {
        1.0
    }
}

impl ApplicationHandler for App {
    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        log::info!("android lifecycle: suspended — tearing down Vulkan surface and pausing audio");
        android_bridge::adpf_close();
        self.surface_suspended = true;
        if self.android_ime_open {
            self.android_ime_open = false;
            self.android_ime_focus = None;
            android_bridge::set_soft_keyboard_visible(false);
        }
        self.focused = false;
        self.cursor_inside = false;
        self.has_cursor = false;
        self.touch_overlay.reset();
        self.keyboard.release();
        self.sprint.reset();
        self.gamepads.discard_gyro_delta();
        if let Some(audio) = &self.audio {
            audio.suspend();
        }
        if self.game.is_some() && self.room.is_none() && !self.paused {
            self.away.paused = true;
            self.paused = true;
        }
        if let Some(backend) = &mut self.backend {
            backend.suspend_surface();
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            if self.surface_suspended {
                self.surface_suspended = false;
                if let (Some(window), Some(backend)) = (&self.window, &mut self.backend) {
                    let size = window.inner_size();
                    if let Err(err) = backend.resume_surface(window, (size.width.max(1), size.height.max(1))) {
                        log::error!("android lifecycle: could not resume Vulkan surface: {err}");
                    } else {
                        log::info!("android lifecycle: resumed Vulkan surface");
                    }
                    window.request_redraw();
                }
            }
            if let Some(audio) = &self.audio {
                audio.force_reopen();
            }
            self.focused = true;
            self.gamepads.discard_gyro_delta();
            if std::mem::take(&mut self.away.paused) {
                self.paused = false;
            }
            self.next_frame = Instant::now();
            self.next_present = Instant::now();
            if cfg!(target_os = "android") {
                self.android_ime_dismissed = false;
                self.android_secondary_mode_code = -1;
                self.apply_layout();
            }
            self.poll_android_launch_rom();
            return;
        }

        let size = self.window_size();
        let title = if self.kiu_mode { KIU_WINDOW_TITLE } else { "Zakuro" };
        #[cfg_attr(target_os = "android", allow(unused_mut))]
        let mut attributes = Window::default_attributes()
            .with_title(title)
            .with_inner_size(size)
            .with_min_inner_size(winit::dpi::LogicalSize::new(320.0, 240.0));
        #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
        if self.kiu_mode {
            use winit::platform::wayland::WindowAttributesExtWayland;
            use winit::platform::x11::WindowAttributesExtX11;
            attributes = WindowAttributesExtWayland::with_name(
                attributes,
                icon_upscale::LINUX_DESKTOP_APP_ID,
                icon_upscale::LINUX_DESKTOP_APP_ID,
            );
            attributes = WindowAttributesExtX11::with_name(
                attributes,
                icon_upscale::LINUX_DESKTOP_APP_ID,
                icon_upscale::LINUX_DESKTOP_APP_ID,
            );
            if let Some(dir) = self.data_dir.as_deref() {
                let rom_icon = icon_upscale::cached_rom_icon_path(dir);
                if rom_icon.is_file() {
                    icon_upscale::sync_linux_desktop_icon(&rom_icon);
                } else if let Some(bytes) = self.window_icon {
                    if let Some(fallback) = icon_upscale::ensure_linux_fallback_icon_path(dir, bytes) {
                        icon_upscale::sync_linux_desktop_icon(&fallback);
                    }
                }
            }
        }
        #[cfg(not(target_os = "android"))]
        {
            let cached_icon = self
                .data_dir
                .as_deref()
                .and_then(icon_upscale::load_cached_rom_icon)
                .and_then(|(rgba, w, h)| winit::window::Icon::from_rgba(rgba, w, h).ok());
            if let Some(icon) = cached_icon {
                attributes = attributes.with_window_icon(Some(icon));
            } else if let Some(bytes) = self.window_icon {
                if let Ok(img) = image::load_from_memory(bytes) {
                    let rgba = img.into_rgba8();
                    let (w, h) = rgba.dimensions();
                    if let Ok(icon) = winit::window::Icon::from_rgba(rgba.into_raw(), w, h) {
                        attributes = attributes.with_window_icon(Some(icon));
                    }
                }
            }
        }
        // a backend change waiting to be confirmed: counted before the backend starts (and
        // saved), so a launch that crashes or hangs in it still makes the next one go back
        let trial = if self.options.renderer.is_none() && !cfg!(target_os = "android") {
            self.settings.begin_renderer_trial()
        } else {
            settings::RendererTrial::None
        };
        if trial != settings::RendererTrial::None {
            self.ensure_data_dir_initialized();
            self.settings.save();
        }
        let renderer = self.options.renderer.unwrap_or(match self.settings.renderer {
            Renderer::Vulkan => RendererKind::Vulkan,
            Renderer::OpenGl => {
                if cfg!(target_os = "android") {
                    RendererKind::Vulkan
                } else {
                    RendererKind::OpenGl
                }
            }
        });

        // a backend that does not start hands over to the other one, either way round
        let mut fell_back: Option<(RendererKind, String)> = None;
        let backend = Backend::create(event_loop, attributes.clone(), renderer).or_else(|error| {
            let error = error.trim().to_owned();
            if cfg!(target_os = "android") {
                if renderer != RendererKind::Vulkan {
                    return Err(error);
                }
                log::warn!("Vulkan initialization failed on Android ({error}); falling back to headless software presenter");
                return Backend::create(event_loop, attributes, RendererKind::Software);
            }
            let other = match renderer {
                RendererKind::Vulkan => RendererKind::OpenGl,
                RendererKind::OpenGl => RendererKind::Vulkan,
                RendererKind::Software => return Err(error),
            };
            log::warn!("could not start the {renderer:?} backend, {error}, presenting with {other:?} instead");
            match Backend::create(event_loop, attributes, other) {
                Ok(started) => {
                    fell_back = Some((other, error));
                    Ok(started)
                }
                Err(second) => Err(format!("{renderer:?}: {error}\n{other:?}: {}", second.trim())),
            }
        });
        let as_setting = |kind: RendererKind| if kind == RendererKind::OpenGl { Renderer::OpenGl } else { Renderer::Vulkan };
        if backend.is_ok() {
            let running = fell_back.as_ref().map_or(renderer, |(kind, _)| *kind);
            self.menus.active_renderer = Some(as_setting(running));
        }
        match (&backend, &fell_back, trial) {
            (Ok(_), Some((running, error)), _) if self.options.renderer.is_none() => {
                // the chosen backend does not start here: use the one that did from now on
                let (failed, now) = (as_setting(renderer), as_setting(*running));
                self.settings.confirm_renderer();
                self.settings.renderer = now;
                self.ensure_data_dir_initialized();
                self.settings.save();
                let warning = if now == Renderer::OpenGl {
                    "\n\nWarning: OpenGL (Software) is a legacy fallback and is not performant for 3D gameplay. Updating your GPU drivers may enable Vulkan."
                } else {
                    ""
                };
                self.menus.message = Some(format!(
                    "{} could not start on this computer, so the game is drawn with {} instead \
                     (Settings > Graphics > Backend).{warning}\n\n{error}",
                    failed.display_name(),
                    now.display_name()
                ));
            }
            (Ok(_), None, settings::RendererTrial::Trying { back_to }) => {
                self.menus.backend_trial = Some((
                    self.settings.renderer.name(),
                    back_to.name(),
                    Instant::now() + BACKEND_TRIAL_TIME,
                ));
            }
            (_, _, settings::RendererTrial::WentBack { failed }) => {
                self.menus.message = Some(format!(
                    "Went back to {}: the switch to {} was not confirmed last time \
                     (it may have crashed or shown a black screen).",
                    self.settings.renderer.name(),
                    failed.name()
                ));
            }
            (Err(_), _, settings::RendererTrial::Trying { .. }) => {
                // nothing started: the next launch uses the backend from before the change
                self.settings.revert_renderer();
                self.settings.save();
            }
            _ => {}
        }
        match backend {
            Ok((window, mut backend)) => {
                log::info!("presenting with the {} backend", backend.name());
                let profile = backend.gpu_profile();
                self.menus.gpu_name = profile.name.clone();
                self.menus.vulkan_compat = Some(profile.compat.clone());
                log::info!(
                    "GPU adapter: {} ({:?}, {} MiB VRAM) — {}",
                    profile.name,
                    profile.tier,
                    profile.device_local_mb,
                    profile.compat.summary()
                );
                if self.fresh_kiu_defaults {
                    self.fresh_kiu_defaults = false;
                    let preconfigured = &self.preconfigured_keys;
                    let saved_resolution = self.settings.resolution;
                    let saved_anisotropy = self.settings.anisotropy;
                    let saved_scale = self.settings.scale;
                    let saved_native_60fps = self.settings.native_60fps;
                    let saved_interp = self.settings.frame_interpolation;
                    let saved_top_shape = self.settings.top_shape;
                    let monitor = window.current_monitor().or_else(|| window.primary_monitor());
                    let monitor_size = monitor.as_ref().and_then(safe_monitor_size);
                    let monitor_height = monitor_size.map(|s| s.height);
                    let monitor_logical_height = monitor
                        .as_ref()
                        .zip(monitor_size)
                        .map(|(m, s)| (s.height as f64 / m.scale_factor().max(1.0)).round() as u32);
                    apply_hardware_kiu_defaults(
                        &mut self.settings,
                        &profile,
                        monitor_height,
                        monitor_logical_height,
                    );
                    if cfg!(target_os = "android") {
                        self.settings.top_shape = crate::settings::TopShape::MatchDisplay;
                        if !preconfigured.contains("android_secondary_display")
                            && android_bridge::secondary_display_info().is_some()
                        {
                            self.settings.android_secondary_display =
                                crate::settings::SecondaryDisplayMode::BottomScreen;
                        }
                    } else if !preconfigured.contains("top_shape")
                        && self.settings.top_shape == crate::settings::TopShape::Wide16x9
                        && monitor_size
                            .is_some_and(|s| prefer_wide16x10(s.width, s.height))
                    {
                        self.settings.top_shape = crate::settings::TopShape::Wide16x10;
                    }
                    if preconfigured.contains("resolution") {
                        self.settings.resolution = saved_resolution;
                    }
                    if preconfigured.contains("anisotropy") {
                        self.settings.anisotropy = saved_anisotropy;
                    }
                    if preconfigured.contains("scale") {
                        self.settings.scale = saved_scale;
                    }
                    if preconfigured.contains("native_60fps") {
                        self.settings.native_60fps = saved_native_60fps;
                    }
                    if preconfigured.contains("frame_interpolation") {
                        self.settings.frame_interpolation = saved_interp;
                    }
                    if preconfigured.contains("top_shape") {
                        self.settings.top_shape = saved_top_shape;
                    }
                    self.settings.kiu_defaults_applied = true;
                    if !self.defer_first_run_writes {
                        self.settings.save();
                    }
                    if self.options.scale.is_none() && self.settings.scale != self.scale {
                        self.scale = self.settings.scale;
                        if !self.settings.window_mode.is_fullscreen_like() && !window.is_maximized() {
                            let _ = window.request_inner_size(self.clamped_window_size(&window));
                        }
                    }
                    log::info!(
                        "first-launch KIU defaults for {} ({:?}, vendor=0x{:04x}, {} MiB VRAM, monitor {}): {}x ({}p), window {}x, {}x AF, native_60fps={}, 60fps interp={}",
                        profile.name,
                        profile.tier,
                        profile.vendor_id,
                        profile.device_local_mb,
                        monitor_height.map_or_else(|| "unknown".to_owned(), |h| format!("{h}p")),
                        self.settings.resolution,
                        self.settings.resolution * 240,
                        self.settings.scale,
                        self.settings.anisotropy,
                        self.settings.native_60fps,
                        self.settings.frame_interpolation,
                    );
                }
                backend.set_layout(self.screens());
                let eff_width = self.effective_top_width();
                backend.set_top_width(eff_width);
                let eff_aspect = eff_width / 240.0;
                zakuro_gpu::set_top_aspect(eff_aspect);
                kiu_common::set_target_aspect(eff_aspect);
                zakuro_gpu::set_hud_scale(self.settings.hud_scale);
                zakuro_gpu::set_reticle_scale(self.settings.reticle_scale);
                kiu_common::set_reticle_scale(self.settings.reticle_scale);
                kiu_common::set_expand_land_pitch(self.settings.expand_land_pitch);
                kiu_common::set_reposition_dash_lock_on_only(self.settings.reposition_dash_lock_on_only);
                kiu_common::set_land_camera_distance(self.settings.land_camera_distance);
                kiu_common::set_land_fov_offset(self.settings.land_fov_offset);
                kiu_common::set_air_fov_offset(self.settings.air_fov_offset);
                zakuro_gpu::set_post_fx_config(self.settings.post_fx);
                backend.set_scaling(self.settings.filter.screens(), self.settings.integer_scale);
                backend.set_stereo(self.settings.stereo());
                backend.set_vsync(self.settings.vsync);
                let mut gui = Gui::new(&window);
                gui.set_stereo(self.settings.stereo());
                self.gui = Some(gui);
                self.monitor_refresh_mhz = window.current_monitor().and_then(|m| safe_monitor_refresh_mhz(&m));
                self.window = Some(window);
                self.backend = Some(backend);
                // Initialize SDL3 controller backend before starting the legacy HID/DSU reader
                // so native HID stays paused from startup when SDL3 is active (no HID handle race).
                self.gamepads.ensure_initialized();
                self.gamepads.set_use_sdl_controller(self.settings.use_sdl_controller);
                self.gamepads.start_gyro();
                self.gamepads.set_gyro_enabled(self.settings.pad_gyro);
                self.gamepads.set_gyro_space(self.settings.pad_gyro_space);
                self.gamepads.set_dsu_config(gyro::DsuConfig {
                    enabled: self.settings.dsu_gyro,
                    host: self.settings.dsu_host.clone(),
                    port: self.settings.dsu_port,
                    prefer: self.settings.dsu_prefer,
                });
                let launch_window_mode = if std::env::var("RECOMPLAUNCHER_MODE").ok().as_deref()
                    == Some("bigpicture")
                {
                    WindowMode::Borderless
                } else {
                    self.settings.window_mode
                };
                if launch_window_mode != WindowMode::Windowed {
                    // Window launched straight into fullscreen/borderless without a prior
                    // windowed configure; force a proper size when later returning to Windowed.
                    self.resize_after_full_screen = true;
                    self.apply_window_mode(launch_window_mode);
                }
                if cfg!(target_os = "android") {
                    self.apply_layout();
                }
                // the game the command line names starts on the device the
                // presenter may lend the renderer, once there is one
                if self.kiu_mode && !self.options.test_pattern {
                    self.start_kiu_windowed();
                } else {
                    self.start();
                }
            }
            Err(error) => {
                self.ensure_data_dir_initialized();
                log::error!("could not start the {renderer:?} backend: {error}");
                eprintln!("zakuro: could not start the {renderer:?} backend: {error}");
                // there is no window to say it in, so say it in the system's own
                #[cfg(not(target_os = "android"))]
                {
                    let log = self
                        .data_dir
                        .as_deref()
                        .map(|dir| format!("\n\nThe log is at {}", report::log_file_path(dir).display()))
                        .unwrap_or_default();
                    let _ = rfd::MessageDialog::new()
                        .set_level(rfd::MessageLevel::Error)
                        .set_title("Graphics could not start")
                        .set_description(format!(
                            "Neither Vulkan nor OpenGL could start on this computer. Updating the \
                             graphics driver usually fixes this.\n\n{error}{log}"
                        ))
                        .set_buttons(rfd::MessageButtons::Ok)
                        .show();
                }
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        // Tab is fast forward while a game runs, not a key for moving the
        // interface's focus around
        let (tab, repeat) = match &event {
            WindowEvent::KeyboardInput { event, .. } => (event.physical_key == PhysicalKey::Code(KeyCode::Tab), event.repeat),
            _ => (false, false),
        };
        let in_game = self.game.as_ref().is_some_and(|game| game.system.keyboard_request().is_none())
            && !self.menus.menu_open
            && !self.menus.settings_open;
        // a Tab held down keeps repeating over a message too; also withhold
        // keyboard / non-left mouse / scroll events from egui while actively listening
        // for a new key or mouse binding so scrolling or pressing Space/Enter/Mouse4
        // binds cleanly without activating or scrolling UI widgets.
        let rebind_withheld = (self.menus.rebinding.is_some()
            && matches!(
                &event,
                WindowEvent::KeyboardInput { .. }
                    | WindowEvent::MouseWheel { .. }
                    | WindowEvent::MouseInput {
                        button: MouseButton::Right
                            | MouseButton::Middle
                            | MouseButton::Back
                            | MouseButton::Forward
                            | MouseButton::Other(_),
                        ..
                    }
            ))
            || (self.menus.rebinding_pad.is_some() && matches!(&event, WindowEvent::KeyboardInput { .. }));
        let overlay_touch_withheld = self.touch_overlay.is_visible() && matches!(&event, WindowEvent::Touch(_));
        let withheld = (tab && (in_game || (repeat && self.game.is_some()))) || rebind_withheld || overlay_touch_withheld;
        let consumed = match (&mut self.gui, &self.window) {
            (Some(gui), Some(window)) if !withheld => gui.event(window, &event),
            _ => false,
        };
        match event {
            WindowEvent::Touch(touch) => {
                if self.touch_overlay.is_visible() {
                    let scale = self
                        .gui
                        .as_ref()
                        .map(Gui::pixels_per_point)
                        .or_else(|| self.window.as_ref().map(|w| w.scale_factor() as f32))
                        .unwrap_or(1.0);
                    let _ = self.touch_overlay.handle_winit_touch(touch, scale);
                } else {
                    self.cursor = (touch.location.x as f32, touch.location.y as f32);
                    self.cursor_inside = true;
                    let down = matches!(touch.phase, TouchPhase::Started | TouchPhase::Moved)
                        && !self.pointer_taken(consumed);
                    self.mouse_down = down;
                    self.touch();
                }
            }
            WindowEvent::CloseRequested => {
                self.begin_exit(event_loop);
            }
            // keys let go while another window has the keyboard never come
            WindowEvent::Focused(false) => {
                let was_focused = self.focused;
                self.focused = false;
                self.cursor_inside = false;
                self.has_cursor = false;
                self.abs_pointer_streak = 0;
                self.pending_cursor_warp = None;
                // Preserve the original `Away` across duplicate `Focused(false)` events
                // (common on Wayland Overview / Alt+Tab / popups) so recapture is not lost.
                if was_focused {
                    // a room's others keep playing, so it never pauses there
                    let pause = self.settings.pause_unfocused && self.game.is_some() && self.room.is_none();
                    // the aim in use, read before release() forgets it
                    self.away = leave(pause, self.paused, self.keyboard.aim_mode(), self.settings.recapture_mouse);
                    self.paused |= self.away.paused;
                }
                self.fast_forward_key = false;
                self.mouse_down = false;
                self.tilting_from = None;
                self.set_mouse_aim(None);
                self.modifiers = ModifiersState::empty();
                self.menus.rebind_capture.clear();
                self.keyboard.release();
                self.pad_nav.reset_repeaters();
                self.sprint.reset();
                self.gamepads.discard_gyro_delta();
                self.screen_awake.on_focus_lost();
            }
            WindowEvent::Focused(true) => {
                self.focused = true;
                self.abs_pointer_streak = 0;
                self.pending_cursor_warp = None;
                self.gamepads.discard_gyro_delta();
                let away = std::mem::take(&mut self.away);
                if away.paused {
                    self.paused = false;
                }
                if away.aim.is_some() && self.game.is_some() && !self.menus_blocking_game() {
                    self.set_mouse_aim(away.aim);
                } else if !self.menus_blocking_game() && !self.last_prompt_gamepad {
                    self.maybe_engage_battle_mouse_aim();
                }
                self.sync_cursor_visibility();
            }
            WindowEvent::Moved(_) => {
                if let Some(window) = &self.window {
                    self.monitor_refresh_mhz = window.current_monitor().and_then(|m| safe_monitor_refresh_mhz(&m));
                }
                if self.pending_windowed_restore.as_ref().is_some_and(|p| Instant::now() >= p.until) {
                    self.pending_windowed_restore = None;
                }
                if self.focused
                    && preferred_cursor_grab_mode(
                        self.keyboard.aiming(),
                        self.absolute_pointer_aim,
                        cfg!(target_os = "windows"),
                    ) != CursorGrabMode::None
                {
                    self.reapply_cursor_grab();
                }
            }
            WindowEvent::Resized(size) => {
                if let Some(window) = &self.window {
                    self.monitor_refresh_mhz = window.current_monitor().and_then(|m| safe_monitor_refresh_mhz(&m));
                }
                if cfg!(target_os = "android") {
                    if size.width > 0 && size.height > 0 {
                        if let Some(backend) = &mut self.backend {
                            backend.resize(size.width, size.height);
                        }
                        if self.settings.top_shape == settings::TopShape::MatchDisplay {
                            self.apply_layout();
                        }
                    }
                    return;
                }
                // Expire any stale post-fullscreen restore guard once its settle window elapses.
                if self.pending_windowed_restore.as_ref().is_some_and(|p| Instant::now() >= p.until) {
                    self.pending_windowed_restore = None;
                }
                // Detect external OS/WM un-fullscreen (e.g. clicking a titlebar/compositor shrink action).
                let externally_unfullscreened = self.active_window_mode.is_fullscreen_like()
                    && !(cfg!(target_os = "macos") && self.active_window_mode == WindowMode::Borderless)
                    && self.window.as_ref().is_some_and(|w| w.fullscreen().is_none());
                if externally_unfullscreened {
                    self.active_window_mode = WindowMode::Windowed;
                    self.settings.window_mode = WindowMode::Windowed;
                    self.settings.fullscreen = false;
                    self.settings.save();
                    if let Some(window) = &self.window {
                        if !window.is_decorated() {
                            window.set_decorations(true);
                        }
                    }
                }
                let minimized = self.window.as_ref().is_some_and(|w| w.is_minimized() == Some(true));
                // Guard against degenerate 0x0 / 2x1 sizes sent by Wayland/GNOME Mutter during
                // un-fullscreen or CSD transitions (never collapse the swapchain to 2x1).
                if size.width < 200 || size.height < 150 {
                    if !minimized && self.active_window_mode == WindowMode::Windowed {
                        if let Some(window) = &self.window {
                            let (restore, restore_pos) = match self.pending_windowed_restore.as_ref() {
                                Some(p) => (p.target, p.pos),
                                None => (
                                    self.saved_windowed_size
                                        .map(winit::dpi::Size::Physical)
                                        .unwrap_or_else(|| self.clamped_window_size(window)),
                                    self.saved_windowed_pos,
                                ),
                            };
                            self.pending_windowed_restore = Some(PendingWindowedRestore {
                                target: restore,
                                pos: restore_pos,
                                until: Instant::now() + Duration::from_millis(600),
                                retries_left: 4,
                            });
                            let _ = window.request_inner_size(restore);
                            if let Some(pos) = restore_pos {
                                window.set_outer_position(pos);
                            }
                            window.set_visible(true);
                            window.focus_window();
                            window.request_redraw();
                        }
                    }
                    return;
                }
                // Guard against stale async fullscreen-exit resizes (e.g. Win32 `SWP_ASYNCWINDOWPOS` /
                // Wine / X11 WM bouncing back to full monitor dimensions right after `set_fullscreen(None)`).
                if !minimized && self.active_window_mode == WindowMode::Windowed {
                    if let Some(pending) = self.pending_windowed_restore.as_mut() {
                        if let Some(window) = &self.window {
                            let target_phys = pending.target.to_physical::<u32>(window.scale_factor().max(1.0));
                            let drifted = size.width.abs_diff(target_phys.width) > 32
                                || size.height.abs_diff(target_phys.height) > 32;
                            if drifted && pending.retries_left > 0 {
                                pending.retries_left -= 1;
                                if window.is_maximized() {
                                    window.set_maximized(false);
                                }
                                let _ = window.request_inner_size(pending.target);
                                if let Some(pos) = pending.pos {
                                    window.set_outer_position(pos);
                                }
                                window.request_redraw();
                            }
                        }
                    }
                }
                if self.active_window_mode == WindowMode::Windowed
                    && self.pending_windowed_restore.is_none()
                    && self.window.as_ref().is_some_and(|w| !w.is_maximized())
                {
                    self.saved_windowed_size = Some(size);
                }
                if let Some(backend) = &mut self.backend {
                    backend.resize(size.width, size.height);
                }
                if self.focused
                    && preferred_cursor_grab_mode(
                        self.keyboard.aiming(),
                        self.absolute_pointer_aim,
                        cfg!(target_os = "windows"),
                    ) != CursorGrabMode::None
                {
                    self.reapply_cursor_grab();
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
                self.keyboard.set_modifiers(self.modifiers);
            }
            WindowEvent::KeyboardInput { event, .. } => self.key(event, consumed),
            WindowEvent::MouseInput { state, button, .. } => {
                let pressed = state == ElementState::Pressed;
                let mb = MouseBind::from_winit(button);
                // Rebinding: capture non-left mouse buttons (including multi-key combos like
                // `Ctrl + Right Click` or `Shift + Mouse 4`) cleanly across press and release.
                if button != MouseButton::Left && self.menus.rebinding.is_some() {
                    let committed = if pressed {
                        self.menus.rebind_capture.on_press(InputAtom::Mouse(mb))
                    } else {
                        self.menus.rebind_capture.on_release(InputAtom::Mouse(mb))
                    };
                    if let Some(bind) = committed {
                        if let Some(index) = self.menus.rebinding.take() {
                            self.settings.keys_for_mut(self.menus.rebind_flight).rebind(index, bind);
                            self.apply_settings();
                        }
                    }
                    if !pressed {
                        self.release_mouse_button(button);
                    }
                    return;
                }
                // Releasing a mouse button MUST unconditionally clear every input channel
                // it could have activated on press (explicit `Keys` bind, bottom-screen touch,
                // fire, menu Cancel `B`, stylus, middle-click, or tilt). Checking current
                // `aiming()` or `in_top_only_battle` on release causes stuck holds whenever
                // clicking a pulled-up bottom-screen button (e.g. Pause -> Exit Chapter)
                // transitions layouts/modes before the physical button is released.
                if !pressed {
                    self.release_mouse_button(button);
                    return;
                }
                let is_kiu = self.game.as_ref().is_some_and(|game| game.is_kiu);
                if state == ElementState::Pressed {
                    self.gamepad_hid_cursor = false;
                    if !consumed {
                        self.last_prompt_gamepad = false;
                    }
                    self.sync_cursor_visibility();
                }
                let in_top_only_battle = self.game.as_ref().is_some_and(|g| {
                    g.is_kiu
                        && !g.kiu.on_title
                        && g.kiu.is_active_play_layout()
                        && (g.out_of_play <= IN_PLAY_QUIET || g.kiu.out_of_play <= 90)
                });
                // In KIU battle, clicking the mouse/trackpad seamlessly engages mouse aim
                // WITHOUT disabling gamepad sticks/gyro/triggers (simultaneous hybrid play!).
                // In `TopOnly` battle (where no bottom screen is visible), an explicit click
                // also clears any accidental `1` (manual_aim_off) latch so LMB always fires.
                if !self.pointer_taken(consumed) {
                    if in_top_only_battle && self.manual_aim_off {
                        self.manual_aim_off = false;
                    }
                    self.maybe_engage_battle_mouse_aim();
                    if self.focused
                        && preferred_cursor_grab_mode(
                            self.keyboard.aiming(),
                            self.absolute_pointer_aim,
                            cfg!(target_os = "windows"),
                        ) != CursorGrabMode::None
                        && self.cursor_grab_pending
                    {
                        self.reapply_cursor_grab();
                    }
                }
                let to_game = self.game.is_some()
                    && !self.menus_blocking_game()
                    && (self.keyboard.aiming() || !self.pointer_taken(consumed));
                let in_land = self.in_kiu_land_battle();
                self.keyboard.set_zoom_context(in_land);

                let mut next_mouse = self.keyboard.held_mouse().to_vec();
                if !next_mouse.contains(&mb) {
                    next_mouse.push(mb);
                }
                let held_keys = self.keyboard.held_keys().to_vec();

                if to_game && in_land {
                    let atom = InputAtom::Mouse(mb);
                    let zoom_in = self.live_keys.camera_zoom_in.contains_atom(atom)
                        && self.live_keys.is_active_held(
                            self.live_keys.camera_zoom_in,
                            &held_keys,
                            &next_mouse,
                            self.modifiers,
                            true,
                        );
                    let zoom_out = self.live_keys.camera_zoom_out.contains_atom(atom)
                        && self.live_keys.is_active_held(
                            self.live_keys.camera_zoom_out,
                            &held_keys,
                            &next_mouse,
                            self.modifiers,
                            true,
                        );
                    if zoom_in || zoom_out {
                        self.keyboard.mouse_bind(mb, true);
                        self.apply_land_camera_zoom_step(if zoom_in { 1.0 } else { -1.0 });
                        return;
                    }
                }

                // Explicit mouse button / combo bindings take full precedence over default mouse
                // shortcuts with zero double-triggering. Keep bottom-screen menu clicks working for
                // bare Left Click and menu Cancel (B) working for bare Right Click (when only bound
                // to camera pan) while not aiming — except in `TopOnly` battle where no bottom
                // screen exists and LMB must always dispatch its combat bind (Fire / L).
                let atom = InputAtom::Mouse(mb);
                let non_camera_bound = self.live_keys.matches_non_camera_held(
                    atom,
                    &held_keys,
                    &next_mouse,
                    self.modifiers,
                );
                let handled_by_bind = if is_kiu {
                    self.live_keys.matches_any_held(
                        atom,
                        &held_keys,
                        &next_mouse,
                        self.modifiers,
                        in_land,
                    )
                } else {
                    non_camera_bound
                };
                let combo_matched = self.live_keys.matches_combo_held(
                    atom,
                    &held_keys,
                    &next_mouse,
                    self.modifiers,
                    in_land,
                );
                if handled_by_bind {
                    if !combo_matched && button == MouseButton::Left && !self.keyboard.aiming() && !in_top_only_battle {
                        if !self.pointer_taken(consumed) && self.restore_hidden_unified_menu() {
                            return;
                        }
                        self.mouse_down = !self.pointer_taken(consumed);
                        self.touch_drag_captured = self.mouse_down && self.map_cursor_to_bottom_touch().is_some();
                        self.touch();
                    } else if !combo_matched
                        && button == MouseButton::Right
                        && is_kiu
                        && !self.keyboard.aiming()
                        && !in_top_only_battle
                        && !non_camera_bound
                    {
                        if to_game {
                            self.keyboard.set_menu_button(PadState::B, true);
                        }
                    } else {
                        if to_game
                            && self.live_keys.toggle_bottom.contains_atom(atom)
                            && self.live_keys.is_active_held(
                                self.live_keys.toggle_bottom,
                                &held_keys,
                                &next_mouse,
                                self.modifiers,
                                in_land,
                            )
                        {
                            if let Some(game) = &mut self.game {
                                if game.is_kiu {
                                    game.toggle_bottom_pressed = true;
                                }
                            }
                        }
                        if to_game
                            && self.in_together_match_hud()
                            && self.live_keys.toggle_team_bars.contains_atom(atom)
                            && self.live_keys.is_active_held(
                                self.live_keys.toggle_team_bars,
                                &held_keys,
                                &next_mouse,
                                self.modifiers,
                                in_land,
                            )
                        {
                            self.toggle_together_match_team_bars();
                        }
                        if to_game {
                            self.keyboard.mouse_bind(mb, true);
                        }
                    }
                    return;
                }

                // Track unbound mouse buttons as held while playing so multi-key mouse combos
                // (e.g. `Mouse 4 + E`) can see them held even when bare `Mouse 4` is unbound.
                if to_game {
                    self.keyboard.mouse_bind(mb, true);
                }

                if button == MouseButton::Left && (self.keyboard.aiming() || in_top_only_battle) {
                    self.keyboard.fire(true);
                } else if button == MouseButton::Left {
                    if !self.pointer_taken(consumed) && self.restore_hidden_unified_menu() {
                        return;
                    }
                    self.mouse_down = !self.pointer_taken(consumed);
                    self.touch_drag_captured = self.mouse_down && self.map_cursor_to_bottom_touch().is_some();
                    self.touch();
                }
                // Non-KIU fallbacks and KIU menu navigation when mouse buttons are unbound from Keys:
                // (In KIU battle, Free Camera Pan and Center Camera are driven by `Keys::free_camera`
                // and `Keys::center_camera` above so rebinding or unbinding them takes effect cleanly.)
                if button == MouseButton::Middle && !is_kiu {
                    self.keyboard.mouse_button(PadState::DOWN, true);
                }
                if button == MouseButton::Right && self.keyboard.aiming() {
                    if !is_kiu {
                        self.keyboard.stylus(true);
                    }
                } else if button == MouseButton::Right {
                    if is_kiu {
                        if to_game {
                            self.keyboard.set_menu_button(PadState::B, true);
                        }
                    } else if !self.pointer_taken(consumed) {
                        self.tilting_from = Some(self.cursor);
                        self.tilt();
                    }
                } else if button == MouseButton::Back && is_kiu && !self.keyboard.aiming() && to_game {
                    self.keyboard.set_menu_button(PadState::B, true);
                }
            }
            // Scroll wheel: binds (single or combo like `Ctrl + Scroll Up`) when rebinding,
            // triggers explicit Keys / camera zoom bindings when matched, otherwise cycles powers
            // (D-Left / D-Right) while aiming or zooms when `scroll_wheel_zoom` is enabled on land.
            WindowEvent::MouseWheel { delta, .. } => {
                let (dy, line_delta) = match delta {
                    MouseScrollDelta::LineDelta(_, y) => (y, y),
                    MouseScrollDelta::PixelDelta(position) => {
                        let px = position.y as f32;
                        (px, px / input::MENU_WHEEL_PIXELS_PER_STEP)
                    }
                };
                if dy == 0.0 {
                    return;
                }
                let mb = if dy > 0.0 { MouseBind::WheelUp } else { MouseBind::WheelDown };
                if self.menus.rebinding.is_some() {
                    if let Some(bind) = self.menus.rebind_capture.on_press(InputAtom::Mouse(mb)) {
                        if let Some(index) = self.menus.rebinding.take() {
                            self.settings.keys_for_mut(self.menus.rebind_flight).rebind(index, bind);
                            self.apply_settings();
                        }
                    }
                    return;
                }
                let to_game = self.game.is_some()
                    && !self.menus_blocking_game()
                    && !self.touch_overlay.is_visible()
                    && (self.keyboard.aiming() || !self.pointer_taken(consumed));
                if !to_game {
                    return;
                }
                let in_kiu_land_battle = self.in_kiu_land_battle();
                let in_kiu_battle = self.in_kiu_battle();
                let is_kiu = self.game.as_ref().is_some_and(|g| g.is_kiu);
                self.keyboard.set_zoom_context(in_kiu_land_battle);
                let held_keys = self.keyboard.held_keys();
                let held_mouse = self.keyboard.held_mouse();
                if in_kiu_land_battle {
                    let zoom_in = self.live_keys.is_active_wheel(
                        self.live_keys.camera_zoom_in,
                        mb,
                        held_keys,
                        held_mouse,
                        self.modifiers,
                        true,
                    );
                    let zoom_out = self.live_keys.is_active_wheel(
                        self.live_keys.camera_zoom_out,
                        mb,
                        held_keys,
                        held_mouse,
                        self.modifiers,
                        true,
                    );
                    if zoom_in || zoom_out {
                        self.apply_land_camera_zoom_step(if zoom_in { 1.0 } else { -1.0 });
                        return;
                    }
                }
                if self.live_keys.matches_any_wheel(
                    mb,
                    held_keys,
                    held_mouse,
                    self.modifiers,
                    in_kiu_land_battle,
                ) {
                    if self.live_keys.is_active_wheel(
                        self.live_keys.toggle_bottom,
                        mb,
                        held_keys,
                        held_mouse,
                        self.modifiers,
                        in_kiu_land_battle,
                    ) {
                        if let Some(game) = &mut self.game {
                            if game.is_kiu {
                                game.toggle_bottom_pressed = true;
                            }
                        }
                    }
                    if self.in_together_match_hud()
                        && self.live_keys.is_active_wheel(
                            self.live_keys.toggle_team_bars,
                            mb,
                            held_keys,
                            held_mouse,
                            self.modifiers,
                            in_kiu_land_battle,
                        )
                    {
                        self.toggle_together_match_team_bars();
                    }
                    self.keyboard.mouse_wheel_bind(mb);
                } else if in_kiu_land_battle && self.settings.scroll_wheel_zoom {
                    self.apply_land_camera_zoom_step(dy);
                } else if self.keyboard.aiming() || !is_kiu {
                    self.keyboard.wheel(if dy > 0.0 { PadState::LEFT } else { PadState::RIGHT });
                } else if input::can_menu_wheel_navigate(
                    is_kiu,
                    self.menus_blocking_game(),
                    self.touch_overlay.is_visible(),
                    self.keyboard.aiming(),
                    in_kiu_battle,
                ) {
                    // Respect Stereo 3D SBS / Half-SBS pointer mapping so scrolling works
                    // identically across 2D, SBS, and Half-SBS viewports.
                    let in_viewport = self.window.as_ref().is_none_or(|w| {
                        let size = w.inner_size();
                        let (win_w, win_h, cx, cy) = zakuro_gpu::stereo_unmap_pointer(
                            size.width,
                            size.height,
                            self.settings.stereo(),
                            self.cursor.0,
                            self.cursor.1,
                        );
                        cx >= 0.0 && cy >= 0.0 && cx <= win_w as f32 && cy <= win_h as f32
                    });
                    if in_viewport {
                        let layout = self
                            .game
                            .as_ref()
                            .map_or(zakuro_gpu::ScreenLayout::LargeTop, |g| g.kiu.layout);
                        let (dir_up, dir_down) = input::menu_wheel_axes(layout);
                        if self.keyboard.menu_wheel_delta(dir_up, dir_down, line_delta) {
                            self.menu_hover.on_non_mouse_nav();
                        }
                    }
                }
            }
            WindowEvent::CursorEntered { .. } => {
                self.cursor_inside = true;
                self.abs_pointer_streak = 0;
                if self.focused
                    && preferred_cursor_grab_mode(
                        self.keyboard.aiming(),
                        self.absolute_pointer_aim,
                        cfg!(target_os = "windows"),
                    ) != CursorGrabMode::None
                    && self.cursor_grab_pending
                {
                    self.reapply_cursor_grab();
                }
                self.sync_cursor_visibility();
                if !self.cursor_visible {
                    if let Some(window) = &self.window {
                        window.set_cursor_visible(false);
                    }
                }
            }
            WindowEvent::CursorLeft { .. } => {
                self.cursor_inside = false;
                self.abs_pointer_streak = 0;
                self.menu_hover.clear();
            }
            WindowEvent::CursorMoved { position, .. } => {
                let next = (position.x as f32, position.y as f32);
                if is_synthetic_cursor_warp(&mut self.pending_cursor_warp, next) {
                    self.cursor = next;
                    self.has_cursor = true;
                    self.cursor_inside = true;
                    return;
                }
                let prev = self.cursor;
                let had_cursor = self.has_cursor;
                let moved = had_cursor
                    && ((next.0 - prev.0).abs() > 0.0 || (next.1 - prev.1).abs() > 0.0);
                self.cursor = next;
                self.has_cursor = true;
                self.cursor_inside = true;
                let abs_delta = absolute_pointer_delta(
                    prev,
                    next,
                    had_cursor,
                    self.last_relative_motion,
                    Instant::now(),
                );
                if bump_absolute_pointer_streak(&mut self.abs_pointer_streak, abs_delta.is_some())
                    && !self.absolute_pointer_aim
                {
                    self.absolute_pointer_aim = true;
                    // On X11/Wayland/Gamescope switch to unlocked hidden cursor; on Windows keep
                    // confined + center-warp so touchpads/absolute pointers never hit the frame.
                    if let Some(mode) = self.keyboard.aim_mode() {
                        self.set_mouse_aim(Some(mode));
                    }
                }
                if moved {
                    self.gamepad_hid_cursor = false;
                    self.gyro_pointer.hide();
                    self.sync_cursor_visibility();
                }
                if moved && !self.pointer_taken(consumed) {
                    self.maybe_engage_battle_mouse_aim();
                    if let Some(delta) = abs_delta {
                        if self.keyboard.aiming() {
                            let (speed, inv_x, inv_y) = self.mouse_aim_params();
                            let (x, y) = aim_delta(delta, speed, inv_x, inv_y);
                            self.keyboard.aim_by(x, y);
                        }
                    }
                }
                // Windows self-healing cursor lock & infinite-turn touchpad re-centering:
                // - If locked raw-mouse aim ever drifted >6px from window center (e.g. OS/overlay
                //   dropped `ClipCursor`), immediately snap `ClipCursor` + `SetCursorPos` back on.
                // - If `CursorMoved`-only aim (e.g. Precision Touchpad) moved >12px from center,
                //   warp straight back to window center so 360-degree Land Battle turning never
                //   reaches the window frame or screen edge.
                #[cfg(target_os = "windows")]
                if self.focused && self.keyboard.aiming() && !self.menus_blocking_game() {
                    if let Some(window) = &self.window {
                        let size = window.inner_size();
                        if size.width > 32 && size.height > 32 {
                            let cx = (size.width / 2) as f32;
                            let cy = (size.height / 2) as f32;
                            let dx_c = (next.0 - cx).abs();
                            let dy_c = (next.1 - cy).abs();
                            if !self.absolute_pointer_aim {
                                if dx_c > 6.0 || dy_c > 6.0 {
                                    self.reapply_cursor_grab();
                                }
                            } else if dx_c > 12.0 || dy_c > 12.0 {
                                let target = winit::dpi::PhysicalPosition::new(cx as f64, cy as f64);
                                if window.set_cursor_position(target).is_ok() {
                                    self.pending_cursor_warp = Some((cx, cy));
                                    self.cursor = (cx, cy);
                                }
                            }
                        }
                    }
                }
                if !self.settings.menu_mouse_hover
                    || self.pointer_taken(consumed)
                    || self.menus_blocking_game()
                    || self.touch_overlay.is_visible()
                    || self.keyboard.aiming()
                {
                    self.menu_hover.clear();
                } else if moved && self.game.as_ref().is_some_and(|g| g.is_kiu) {
                    let mapped = self.map_cursor_to_bottom_touch();
                    self.menu_hover.on_pointer_move(mapped);
                }
                self.touch();
                self.tilt();
            }
            WindowEvent::HoveredFile(_) => {
                if let KiuLauncher::NeedsRom { hovered_file, .. } = &mut self.kiu_launcher {
                    *hovered_file = true;
                }
            }
            WindowEvent::HoveredFileCancelled => {
                if let KiuLauncher::NeedsRom { hovered_file, .. } = &mut self.kiu_launcher {
                    *hovered_file = false;
                }
            }
            WindowEvent::DroppedFile(path) => {
                if self.kiu_mode && matches!(self.kiu_launcher, KiuLauncher::NeedsRom { .. }) {
                    self.launch_kiu_path(path, false, true);
                } else if self.game.is_some()
                    && (path.is_dir() || mod_manager::is_supported_mod_archive(&path))
                {
                    if let Some(data_dir) = self.data_dir.clone() {
                        let program_id = self.active_mod_program_id();
                        self.refresh_mods_ui();
                        self.menus.settings_open = true;
                        self.menus.settings_tab = menus::SettingsTab::Mods;
                        self.menus.mods.notice = None;
                        self.menus.mods.worker.start_local_import(data_dir, program_id, path);
                    }
                }
            }
            WindowEvent::RedrawRequested => self.step(event_loop),
            _ => {}
        }
    }

    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _device: DeviceId, event: DeviceEvent) {
        // raw movement, which keeps coming with the pointer locked in place
        if let DeviceEvent::MouseMotion { delta } = event {
            let Some(delta) = sanitize_relative_mouse_delta(delta) else {
                return;
            };
            self.last_relative_motion = Some(Instant::now());
            self.abs_pointer_streak = 0;
            self.pending_cursor_warp = None;
            self.gamepad_hid_cursor = false;
            if delta.0.hypot(delta.1) > 8.0 && !self.overlay_open() {
                self.last_prompt_gamepad = false;
            }
            if self.absolute_pointer_aim {
                self.absolute_pointer_aim = false;
                // Upgrade back to locked cursor grab once a standard relative mouse moves.
                if let Some(mode) = self.keyboard.aim_mode() {
                    self.set_mouse_aim(Some(mode));
                }
            }
            if self.focused && !self.paused && !self.menus_blocking_game() {
                if self.keyboard.aiming() {
                    if self.cursor_grab_pending || !self.cursor_inside {
                        self.reapply_cursor_grab();
                    }
                } else if self.cursor_inside || self.active_window_mode.is_fullscreen_like() {
                    self.maybe_engage_battle_mouse_aim();
                }
            }
            self.sync_cursor_visibility();
            let (speed, inv_x, inv_y) = self.mouse_aim_params();
            let (x, y) = aim_delta(delta, speed, inv_x, inv_y);
            self.keyboard.aim_by(x, y);
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }
}

impl App {
    /// the console's settings for a game, from the command line and the
    /// settings.
    fn config(&self) -> Config {
        let interpret = self.options.interpreter || !self.settings.recompiled;
        let hardware_renderer = self.options.hardware_rasterizer.unwrap_or(self.settings.hardware_rasterizer);
        let (aot_overrides, aot_plugin_state, aot_hints) = if self.kiu_mode && !interpret {
            let pid = self.active_mod_program_id();
            kiu_common::set_kiu_bss_shift_for_program(pid);
            let hash = kiu_common::default_text_hash(pid);
            #[cfg(not(target_os = "horizon"))]
            let skip_overrides = zakuro_core::lockstep::is_enabled();
            #[cfg(target_os = "horizon")]
            let skip_overrides = false;
            if skip_overrides {
                (Vec::new(), None, kiu_common::builtin_hints(pid, hash))
            } else {
                (
                    kiu_common::overrides_for(pid, hash).to_vec(),
                    Some(kiu_common::default_plugin_state()),
                    kiu_common::builtin_hints(pid, hash),
                )
            }
        } else {
            (Vec::new(), None, Vec::new())
        };
        let effective_language = if self.kiu_mode {
            let pid = self.active_mod_program_id();
            self.settings.language.clamp_for_kiu_program(pid)
        } else {
            self.settings.language
        };
        Config {
            new3ds: self.options.new3ds,
            data_dir: self.data_dir.clone(),
            language: effective_language.code(),
            recompiled: self.options.recompiled.clone().filter(|_| !interpret).map(Into::into),
            linked: self.linked.filter(|_| !interpret),
            find_recompiled: !interpret && !self.kiu_mode,
            aot_overrides,
            aot_plugin_state,
            aot_hints,
            hardware_renderer,
            gpu_thread: Some(hardware_renderer),
            texture_packs: self.settings.texture_packs,
            interpolate: self.settings.frame_interpolation,
            enhancements: self
                .settings
                .enhancements
                .iter()
                .filter_map(|(id, names)| Some((u64::from_str_radix(id, 16).ok()?, names.clone())))
                .collect(),
            resolution: self.options.resolution.unwrap_or(self.settings.resolution).clamp(1, zakuro_gpu::MAX_SCALE),
            device: self.backend.as_ref().and_then(Backend::shared_device).or_else(|| {
                if std::env::var_os("ZAKURO_HEADLESS_TWIN_PNG").is_some() {
                    return zakuro_gpu::SharedDevice::new().ok().map(std::sync::Arc::new);
                }
                None
            }),
            username: self.nickname(),
            console_id: self.settings.console_id,
            slider_3d: self.settings.slider_3d(),
            online_mode: self.settings.online_mode,
            ..Config::default()
        }
    }

    /// starts what the command line asks for, the test pattern or a game.
    fn start(&mut self) {
        if self.options.test_pattern {
            // the test pattern has no CPU program to run, paused keeps just
            // presenting what is there
            let system = paint_test_pattern(self.config());
            self.game = Some(Running::new(system, PathBuf::new(), "test pattern".to_owned()));
            self.paused = true;
        } else if let Some(rom) = self.options.rom.clone() {
            if let Err(error) = self.play(Path::new(&rom)) {
                eprintln!("zakuro: {error}");
                std::process::exit(1);
            }
        }
        if self.options.profile {
            if let Some(game) = &mut self.game {
                game.system.enable_profiler();
            }
        }
    }

    fn compile_kiu_cli_only(&mut self) {
        self.ensure_data_dir_initialized();
        let imported = self.data_dir.as_deref().and_then(find_imported_kiu_rom);
        let Some(rom_path) = self
            .options
            .rom
            .as_deref()
            .map(PathBuf::from)
            .or_else(|| self.settings.rom_path.as_ref().filter(|p| p.is_file()).cloned())
            .or(imported)
        else {
            eprintln!("{KIU_WINDOW_TITLE}: --compile-only requires a ROM path (pass --rom <path>)");
            std::process::exit(1);
        };
        let jp_voices = self.settings.voice_language == VoiceLanguage::Japanese;
        let (title, code_bytes, _modded, text_hash) =
            match prepare_kiu_rom(&rom_path, self.data_dir.as_deref(), jp_voices) {
                Ok(prepared) => prepared,
                Err(notice) => {
                    eprintln!("{KIU_WINDOW_TITLE}: {}", notice.heading);
                    for line in notice.paragraphs {
                        if !line.is_empty() {
                            eprintln!("  {line}");
                        }
                    }
                    std::process::exit(1);
                }
            };
        let program_id = title.program_id();
        let cache_path = kiu_cache_path(self.data_dir.as_deref(), program_id, text_hash);
        if load_kiu_aot_cache(&cache_path, program_id, text_hash).is_some() {
            println!("{KIU_WINDOW_TITLE}: AOT cache already up to date ({})", cache_path.display());
            return;
        }
        println!(
            "{KIU_WINDOW_TITLE}: compiling AOT cache for {} -> {}",
            rom_path.display(),
            cache_path.display()
        );
        if let Err(err) = compile_and_cache_kiu_aot(&title, &code_bytes, text_hash, &cache_path, None) {
            eprintln!("{KIU_WINDOW_TITLE}: AOT compilation failed: {err}");
            std::process::exit(1);
        }
        println!("{KIU_WINDOW_TITLE}: AOT cache ready ({})", cache_path.display());
    }

    fn start_kiu_headless(&mut self) {
        let Some(rom_path) = self
            .options
            .rom
            .as_deref()
            .map(PathBuf::from)
            .or_else(|| self.settings.rom_path.clone())
        else {
            eprintln!("{KIU_WINDOW_TITLE}: --headless requires a ROM path");
            std::process::exit(1);
        };
        let jp_voices = self.settings.voice_language == VoiceLanguage::Japanese;
        let (title, code_bytes, modded, text_hash) = match prepare_kiu_rom(&rom_path, self.data_dir.as_deref(), jp_voices) {
            Ok(prepared) => prepared,
            Err(notice) => {
                eprintln!("{KIU_WINDOW_TITLE}: {}", notice.heading);
                for line in notice.paragraphs {
                    if !line.is_empty() {
                        eprintln!("  {line}");
                    }
                }
                std::process::exit(1);
            }
        };
        let interpret = self.options.interpreter || !self.settings.recompiled;
        let loaded_aot = if !interpret && self.options.recompiled.is_none() {
            let program_id = title.program_id();
            let cache_path = kiu_cache_path(self.data_dir.as_deref(), program_id, text_hash);
            match load_kiu_aot_cache(&cache_path, program_id, text_hash) {
                Some(loaded) => Some(loaded),
                None => match compile_and_cache_kiu_aot(&title, &code_bytes, text_hash, &cache_path, None) {
                    Ok(loaded) => Some(loaded),
                    Err(err) => {
                        eprintln!("{KIU_WINDOW_TITLE}: AOT compilation failed: {err}");
                        std::process::exit(1);
                    }
                },
            }
        } else {
            None
        };
        if let Err(err) = self.boot_kiu_system(&rom_path, title, Some((code_bytes, modded)), loaded_aot) {
            eprintln!("{KIU_WINDOW_TITLE}: {err}");
            std::process::exit(1);
        }
        if self.options.profile {
            if let Some(game) = &mut self.game {
                game.system.enable_profiler();
            }
        }
    }

    fn start_kiu_windowed(&mut self) {
        let launch_rom = android_bridge::take_launch_rom();
        let imported = self.data_dir.as_deref().and_then(find_imported_kiu_rom);
        let candidate = launch_rom
            .or_else(|| self.options.rom.as_deref().map(PathBuf::from))
            .or_else(|| self.settings.rom_path.as_ref().filter(|p| p.is_file()).cloned())
            .or(imported)
            .or_else(|| self.settings.rom_path.clone());
        match candidate {
            Some(path) => {
                self.launch_kiu_path(path, false, true);
            }
            None => {
                self.kiu_launcher = KiuLauncher::NeedsRom { notice: None, hovered_file: false };
            }
        }
    }

    fn launch_kiu_path(&mut self, rom_path: PathBuf, force_rebuild: bool, persist_rom_path: bool) {
        let jp_voices = self.settings.voice_language == VoiceLanguage::Japanese;
        let (title, code_bytes, modded, text_hash) = match prepare_kiu_rom(&rom_path, self.data_dir.as_deref(), jp_voices) {
            Ok(prepared) => prepared,
            Err(notice) => {
                self.kiu_launcher = KiuLauncher::NeedsRom { notice: Some(notice), hovered_file: false };
                return;
            }
        };
        self.launch_kiu_prepared(rom_path, title, code_bytes, modded, text_hash, force_rebuild, persist_rom_path);
    }

    #[allow(clippy::too_many_arguments)]
    fn launch_kiu_prepared(
        &mut self,
        rom_path: PathBuf,
        title: zakuro_fs::Title,
        code_bytes: Vec<u8>,
        modded: bool,
        text_hash: u64,
        force_rebuild: bool,
        persist_rom_path: bool,
    ) {
        self.ensure_data_dir_initialized();
        let interpret = self.options.interpreter || !self.settings.recompiled;
        let use_aot = !interpret && self.options.recompiled.is_none();
        let import_dir = if self.options.rom.is_some() {
            // CLI-provided ROMs (via `--rom <path>`, positional `<path>`, or RecompLauncher's
            // `{input:game}`) load in place instead of duplicating 1.6 GB into `{data}/game/`,
            // while still running the full AOT recompilation & caching pipeline.
            None
        } else {
            self.data_dir
                .clone()
                .filter(|dir| !same_file_path(&rom_path, &kiu_imported_rom_path(dir, &rom_path)))
        };
        let needs_import = import_dir.is_some();

        let program_id = title.program_id();
        let cache_path = kiu_cache_path(self.data_dir.as_deref(), program_id, text_hash);
        if force_rebuild {
            let _ = std::fs::remove_file(&cache_path);
        }

        if !needs_import {
            if persist_rom_path && self.settings.rom_path.as_ref() != Some(&rom_path) {
                self.settings.rom_path = Some(rom_path.clone());
                self.settings.save();
            }
            if !use_aot {
                if let Err(err) = self.boot_kiu_system(&rom_path, title, Some((code_bytes, modded)), None) {
                    self.kiu_launcher = KiuLauncher::NeedsRom {
                        notice: Some(kiu_common::RomNotice::unreadable(
                            rom_path.file_name().and_then(|n| n.to_str()).unwrap_or("rom"),
                            &err,
                        )),
                        hovered_file: false,
                    };
                } else {
                    self.kiu_launcher = KiuLauncher::Playing;
                }
                return;
            }
            if !force_rebuild {
                if let Some(loaded) = load_kiu_aot_cache(&cache_path, program_id, text_hash) {
                    match self.boot_kiu_system(&rom_path, title, Some((code_bytes, modded)), Some(loaded)) {
                        Ok(()) => self.kiu_launcher = KiuLauncher::Playing,
                        Err(err) => {
                            self.kiu_launcher = KiuLauncher::NeedsRom {
                                notice: Some(kiu_common::RomNotice::unreadable(
                                    rom_path.file_name().and_then(|n| n.to_str()).unwrap_or("rom"),
                                    &err,
                                )),
                                hovered_file: false,
                            };
                        }
                    }
                    return;
                }
            }
        }

        let initial_stage = if needs_import { KIU_STAGE_IMPORTING } else { KIU_STAGE_COMPILING };
        let progress = std::sync::Arc::new(KiuCompileProgress {
            copy_done: std::sync::atomic::AtomicU64::new(0),
            copy_total: std::sync::atomic::AtomicU64::new(0),
            importing: std::sync::atomic::AtomicBool::new(needs_import),
            done: std::sync::atomic::AtomicUsize::new(0),
            total: std::sync::atomic::AtomicUsize::new(0),
            stage: std::sync::atomic::AtomicU8::new(initial_stage),
        });
        let progress_worker = std::sync::Arc::clone(&progress);
        let data_dir = self.data_dir.clone();
        let (send, receiver) = std::sync::mpsc::channel();
        let spawn = std::thread::Builder::new()
            .name("kiu-aot-compile".into())
            .stack_size(16 << 20)
            .spawn(move || {
                let res = (|| -> Result<KiuPreparedBoot, String> {
                    let (final_path, final_title) = if let Some(dir) = import_dir {
                        // Drop the handle to the user's original ROM before re-opening the imported copy
                        // so the original file can be moved or deleted immediately after import.
                        drop(title);
                        let imported_path = import_kiu_rom(&rom_path, &dir, Some(&progress_worker))?;
                        let mut reopened = zakuro_fs::Title::load(&imported_path)
                            .map_err(|err| format!("could not open imported ROM {}: {err}", imported_path.display()))?;
                        zakuro_core::mods::lay(&mut reopened, data_dir.as_deref());
                        (imported_path, reopened)
                    } else {
                        (rom_path, title)
                    };

                    let loaded = if use_aot {
                        if !force_rebuild {
                            if let Some(cached) = load_kiu_aot_cache(&cache_path, program_id, text_hash) {
                                progress_worker.stage.store(KIU_STAGE_STARTING, std::sync::atomic::Ordering::Relaxed);
                                Some(cached)
                            } else {
                                Some(compile_and_cache_kiu_aot(
                                    &final_title,
                                    &code_bytes,
                                    text_hash,
                                    &cache_path,
                                    Some(&progress_worker),
                                )?)
                            }
                        } else {
                            Some(compile_and_cache_kiu_aot(
                                &final_title,
                                &code_bytes,
                                text_hash,
                                &cache_path,
                                Some(&progress_worker),
                            )?)
                        }
                    } else {
                        progress_worker.stage.store(KIU_STAGE_STARTING, std::sync::atomic::Ordering::Relaxed);
                        None
                    };
                    Ok(KiuPreparedBoot {
                        rom_path: final_path,
                        title: final_title,
                        code_bytes,
                        modded,
                        loaded,
                    })
                })();
                let _ = send.send(res);
            });
        match spawn {
            Ok(_) => {
                self.kiu_launcher = KiuLauncher::Compiling(KiuCompileJob { progress, receiver });
            }
            Err(err) => {
                self.kiu_launcher = KiuLauncher::NeedsRom {
                    notice: Some(kiu_common::RomNotice {
                        heading: "Setup Thread Error".to_owned(),
                        paragraphs: vec![format!("Could not start background setup worker: {err}")],
                    }),
                    hovered_file: false,
                };
            }
        }
    }

    fn poll_kiu_compile(&mut self) {
        let KiuLauncher::Compiling(job) = &self.kiu_launcher else {
            return;
        };
        match job.receiver.try_recv() {
            Ok(Ok(prepared)) => {
                if self.settings.rom_path.as_ref() != Some(&prepared.rom_path) {
                    self.settings.rom_path = Some(prepared.rom_path.clone());
                    self.settings.save();
                }
                self.kiu_launcher = KiuLauncher::Playing;
                if let Err(err) = self.boot_kiu_system(
                    &prepared.rom_path,
                    prepared.title,
                    Some((prepared.code_bytes, prepared.modded)),
                    prepared.loaded,
                ) {
                    self.kiu_launcher = KiuLauncher::NeedsRom {
                        notice: Some(kiu_common::RomNotice::unreadable(
                            prepared
                                .rom_path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("rom"),
                            &err,
                        )),
                        hovered_file: false,
                    };
                }
            }
            Ok(Err(err)) => {
                self.kiu_launcher = KiuLauncher::NeedsRom {
                    notice: Some(kiu_common::RomNotice {
                        heading: "Setup Failed".to_owned(),
                        paragraphs: vec![err],
                    }),
                    hovered_file: false,
                };
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.kiu_launcher = KiuLauncher::NeedsRom {
                    notice: Some(kiu_common::RomNotice {
                        heading: "AOT Compilation Failed".to_owned(),
                        paragraphs: vec!["The background AOT compiler stopped unexpectedly.".to_owned()],
                    }),
                    hovered_file: false,
                };
            }
        }
    }

    fn open_picker(&mut self, kind: PendingDialogKind) {
        if self.pending_dialog.is_some() {
            return;
        }
        self.keyboard.release();
        #[cfg(target_os = "android")]
        {
            let (request_id, mime, hint) = match kind {
                PendingDialogKind::SelectKiuRom | PendingDialogKind::ChangeRom => {
                    (android_bridge::PICK_ROM, "*/*", "rom")
                }
                PendingDialogKind::ImportModArchive | PendingDialogKind::ImportModFolder => {
                    (android_bridge::PICK_MOD_ZIP, "application/zip", "mod")
                }
                PendingDialogKind::ImportVoicePack => {
                    (android_bridge::PICK_VOICE_PACK, "*/*", "voice_pack")
                }
                PendingDialogKind::ChooseCameraPicture => {
                    (android_bridge::PICK_IMAGE, "image/*", "image")
                }
                PendingDialogKind::ChooseBackground => {
                    (android_bridge::PICK_BACKGROUND, "image/*", "background")
                }
                PendingDialogKind::ChooseFont => (android_bridge::PICK_FONT, "*/*", "font"),
                PendingDialogKind::ImportSaveFiles => {
                    (android_bridge::PICK_SAVE_FILES, "*/*", "save")
                }
                PendingDialogKind::ImportSettingsPreset => {
                    (android_bridge::PICK_SETTINGS_PRESET, "*/*", "presets")
                }
                PendingDialogKind::ExportSettingsPreset(scope) => {
                    let Some(data_dir) = self.data_dir.clone() else {
                        self.menus.preset_notice =
                            Some((true, "No data directory configured.".to_owned()));
                        return;
                    };
                    let dir = data_dir.join("presets");
                    let _ = std::fs::create_dir_all(&dir);
                    let suggested = scope.default_filename();
                    let dest = dir.join(suggested);
                    if self.export_settings_preset(scope, &dest) {
                        let _ = android_bridge::export_file_to_user(&dest, suggested, "application/toml");
                    }
                    return;
                }
                PendingDialogKind::ExportSave => {
                    let Some(data_dir) = self.data_dir.clone() else {
                        self.menus.save_notice =
                            Some((true, "No data directory configured.".to_owned()));
                        return;
                    };
                    let program_id = self.active_mod_program_id();
                    let suggested = format!("uprising-save-{}.zip", saves::title_id_hex(program_id));
                    let dest_zip = data_dir.join("save_backups").join(&suggested);
                    match saves::export_to_zip_for(&data_dir, program_id, &dest_zip) {
                        Ok(files) => {
                            if android_bridge::export_file_to_user(&dest_zip, &suggested, "application/zip") {
                                self.menus.save_notice = Some((
                                    false,
                                    format!(
                                        "Prepared {} save file(s) ({}) — choose where to save {suggested}.",
                                        files.len(),
                                        files.join(", ")
                                    ),
                                ));
                            } else {
                                self.menus.save_notice = Some((
                                    true,
                                    "Could not open Android file saver for save backup.".to_owned(),
                                ));
                            }
                        }
                        Err(err) => {
                            self.menus.save_notice = Some((true, err));
                        }
                    }
                    return;
                }
                PendingDialogKind::ImportSaveFolder | PendingDialogKind::ChooseFolder => {
                    self.menus.save_notice = Some((
                        true,
                        "Select a .zip backup or .SAV files via Import .SAV Files on Android.".to_owned(),
                    ));
                    return;
                }
            };
            if android_bridge::open_saf_document(request_id, mime, hint) {
                self.pending_dialog = Some(PendingFileDialog::AndroidSaf { kind, request_id });
                self.menus.dialog_open = true;
            } else {
                self.menus.message = Some("Could not open Android file picker.".to_owned());
            }
            return;
        }
        #[cfg(not(target_os = "android"))]
        {
            let (dialog, mode) = match kind {
                PendingDialogKind::ImportSaveFiles => (
                    rfd::FileDialog::new()
                        .set_title("Select Decrypted 3DS Save Files (.SAV or .zip Backup)")
                        .add_filter("3DS Saves (.SAV / .zip)", &["sav", "SAV", "zip", "ZIP"]),
                    DialogMode::PickFiles,
                ),
                PendingDialogKind::ImportSaveFolder => (
                    rfd::FileDialog::new()
                        .set_title("Select 3DS / Checkpoint / Citra / Switch Save Folder"),
                    DialogMode::PickFolder,
                ),
                PendingDialogKind::ExportSave => (
                    rfd::FileDialog::new().set_title("Choose Folder for 3DS Save Backup Export"),
                    DialogMode::PickFolder,
                ),
                PendingDialogKind::ExportSettingsPreset(scope) => (
                    rfd::FileDialog::new()
                        .set_title(format!("Export {} Preset", scope.label()))
                        .set_file_name(scope.default_filename())
                        .add_filter("Uprising Preset (.toml)", &["toml"]),
                    DialogMode::SaveFile,
                ),
                PendingDialogKind::ImportSettingsPreset => (
                    rfd::FileDialog::new()
                        .set_title("Import Controller / UI Settings Preset (.toml)")
                        .add_filter("Uprising Preset (.toml)", &["toml", "TOML"]),
                    DialogMode::PickFile,
                ),
                PendingDialogKind::ImportModArchive => (
                    rfd::FileDialog::new()
                        .set_title("Import Mod or Texture Pack Archive")
                        .add_filter("Mod Archives & Patches", &["zip", "7z", "tar", "gz", "tgz", "xz", "rar", "ips", "bps"]),
                    DialogMode::PickFile,
                ),
                PendingDialogKind::ImportModFolder => (
                    rfd::FileDialog::new().set_title("Select Extracted Mod or Texture Pack Folder"),
                    DialogMode::PickFolder,
                ),
                PendingDialogKind::ImportVoicePack => (
                    rfd::FileDialog::new()
                        .set_title("Select Undub ROM, Japanese KIU ROM, or LayerFS .zip")
                        .add_filter(
                            "3DS ROMs & LayerFS Archives (.3ds, .cia, .cci, .zcci, .zip)",
                            &["3ds", "cci", "zcci", "cia", "cxi", "zcxi", "zcia", "zip"],
                        ),
                    DialogMode::PickFile,
                ),
                PendingDialogKind::SelectKiuRom | PendingDialogKind::ChangeRom => (
                    rfd::FileDialog::new()
                        .set_title("Select Decrypted ROM (.3ds / .cci / .zcci / .cia)")
                        .add_filter(
                            "Nintendo 3DS ROMs (.3ds, .cci, .zcci, .cia)",
                            &["3ds", "cci", "zcci", "cia", "cxi", "zcxi", "zcia"],
                        ),
                    DialogMode::PickFile,
                ),
                PendingDialogKind::ChooseFolder => (
                    rfd::FileDialog::new().set_title("Where your games are"),
                    DialogMode::PickFolder,
                ),
                PendingDialogKind::ChooseCameraPicture => (
                    rfd::FileDialog::new()
                        .set_title("A picture for the cameras")
                        .add_filter("Pictures", &["png", "jpg", "jpeg", "webp", "bmp"]),
                    DialogMode::PickFile,
                ),
                PendingDialogKind::ChooseBackground => (
                    rfd::FileDialog::new()
                        .set_title("A picture for the library")
                        .add_filter("Pictures", &["png", "jpg", "jpeg", "webp", "bmp"]),
                    DialogMode::PickFile,
                ),
                PendingDialogKind::ChooseFont => (
                    rfd::FileDialog::new()
                        .set_title("A font for the game's text")
                        .add_filter("Fonts (.ttf, .otf, .ttc, .otc)", &["ttf", "otf", "ttc", "otc", "TTF", "OTF", "TTC", "OTC"]),
                    DialogMode::PickFile,
                ),
            };
            self.open_file_dialog(kind, dialog, mode);
        }
    }

    #[cfg(not(target_os = "android"))]
    fn open_file_dialog(&mut self, kind: PendingDialogKind, mut dialog: rfd::FileDialog, mode: DialogMode) {
        if self.pending_dialog.is_some() {
            return;
        }
        self.keyboard.release();
        if let Some(window) = &self.window {
            dialog = dialog.set_parent(window);
        }
        #[cfg(target_os = "macos")]
        {
            self.pending_dialog = Some(PendingFileDialog::Deferred { kind, dialog, mode });
            self.menus.dialog_open = true;
        }
        #[cfg(not(target_os = "macos"))]
        {
            let (tx, rx) = std::sync::mpsc::channel();
            let spawn = std::thread::Builder::new()
                .name("kiu-file-dialog".to_owned())
                .spawn(move || {
                    let outcome = match mode {
                        DialogMode::PickFile => DialogOutcome::File(dialog.pick_file()),
                        DialogMode::PickFiles => DialogOutcome::Files(dialog.pick_files()),
                        DialogMode::PickFolder => DialogOutcome::File(dialog.pick_folder()),
                        DialogMode::SaveFile => DialogOutcome::File(dialog.save_file()),
                    };
                    let _ = tx.send(outcome);
                });
            match spawn {
                Ok(_) => {
                    self.pending_dialog = Some(PendingFileDialog::Worker { kind, rx });
                    self.menus.dialog_open = true;
                }
                Err(err) => {
                    log::warn!("could not spawn file dialog worker: {err}");
                    self.menus.save_notice = Some((true, format!("Could not open file picker: {err}")));
                }
            }
        }
    }

    fn poll_android_launch_rom(&mut self) {
        let Some(rom_path) = android_bridge::take_launch_rom() else {
            return;
        };
        log::info!("android intent: launching ROM {}", rom_path.display());
        if self.kiu_mode {
            let jp_voices = self.settings.voice_language == VoiceLanguage::Japanese;
            match prepare_kiu_rom(&rom_path, self.data_dir.as_deref(), jp_voices) {
                Ok((title, code_bytes, modded, text_hash)) => {
                    if self.game.is_some() {
                        self.stop_active_game();
                    }
                    self.menus.menu_open = false;
                    self.menus.settings_open = false;
                    self.menus.options_open = false;
                    self.launch_kiu_prepared(
                        rom_path,
                        title,
                        code_bytes,
                        modded,
                        text_hash,
                        false,
                        true,
                    );
                }
                Err(notice) if self.game.is_some() => {
                    self.menus.message = Some(format!(
                        "{}\n\n{}",
                        notice.heading,
                        notice.paragraphs.join("\n")
                    ));
                }
                Err(notice) => {
                    self.kiu_launcher = KiuLauncher::NeedsRom { notice: Some(notice), hovered_file: false };
                }
            }
        } else if let Err(err) = self.play(&rom_path) {
            self.menus.message = Some(format!("Could not launch {}: {err}", rom_path.display()));
        }
    }

    fn poll_file_dialog(&mut self) {
        #[cfg(target_os = "android")]
        {
            if let Some((path, name)) = android_bridge::take_custom_driver_result() {
                if let Some(drv_path) = path {
                    let display = name.clone().or_else(|| {
                        drv_path.file_name().and_then(|n| n.to_str()).map(ToOwned::to_owned)
                    });
                    self.settings.android_custom_driver_path = Some(drv_path.clone());
                    self.settings.android_custom_driver_name = display;
                    self.settings.save();
                    zakuro_gpu::set_custom_vulkan_driver_with_name(
                        Some(drv_path),
                        self.settings.android_custom_driver_name.clone(),
                    );
                    self.menus.toast = Some((
                        "Custom Vulkan driver saved. Restart app to apply.".to_owned(),
                        Instant::now(),
                    ));
                } else if let Some(err) = name {
                    self.menus.message = Some(format!("Could not install custom Vulkan driver: {err}"));
                }
            }
            let Some(PendingFileDialog::AndroidSaf { kind: _, request_id }) = &self.pending_dialog else {
                self.menus.dialog_open = false;
                return;
            };
            let req = *request_id;
            let Some(picked) = android_bridge::take_picked_file(req) else {
                self.menus.dialog_open = true;
                return;
            };
            let Some(PendingFileDialog::AndroidSaf { kind, .. }) = self.pending_dialog.take() else {
                return;
            };
            self.menus.dialog_open = false;
            self.next_frame = Instant::now();
            let outcome = match kind {
                PendingDialogKind::ImportSaveFiles => DialogOutcome::Files(picked.map(|p| vec![p])),
                _ => DialogOutcome::File(picked),
            };
            self.finish_file_dialog(kind, outcome);
            return;
        }
        #[cfg(target_os = "macos")]
        {
            let Some(PendingFileDialog::Deferred { kind, dialog, mode }) = self.pending_dialog.take() else {
                self.menus.dialog_open = false;
                return;
            };
            self.menus.dialog_open = false;
            let outcome = match mode {
                DialogMode::PickFile => DialogOutcome::File(dialog.pick_file()),
                DialogMode::PickFiles => DialogOutcome::Files(dialog.pick_files()),
                DialogMode::PickFolder => DialogOutcome::File(dialog.pick_folder()),
                DialogMode::SaveFile => DialogOutcome::File(dialog.save_file()),
            };
            self.next_frame = Instant::now();
            self.finish_file_dialog(kind, outcome);
        }
        #[cfg(not(any(target_os = "macos", target_os = "android")))]
        {
            let outcome = match &self.pending_dialog {
                Some(PendingFileDialog::Worker { rx, .. }) => match rx.try_recv() {
                    Ok(outcome) => Some(Ok(outcome)),
                    Err(std::sync::mpsc::TryRecvError::Empty) => None,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Err(())),
                },
                None => {
                    self.menus.dialog_open = false;
                    return;
                }
            };
            let Some(outcome) = outcome else {
                self.menus.dialog_open = true;
                return;
            };
            let Some(PendingFileDialog::Worker { kind, .. }) = self.pending_dialog.take() else {
                return;
            };
            self.menus.dialog_open = false;
            self.next_frame = Instant::now();
            if let Ok(outcome) = outcome {
                self.finish_file_dialog(kind, outcome);
            }
        }
    }

    fn finish_file_dialog(&mut self, kind: PendingDialogKind, outcome: DialogOutcome) {
        match (kind, outcome) {
            (PendingDialogKind::ImportSaveFiles, DialogOutcome::Files(Some(files))) => {
                self.import_kiu_saves(&files);
            }
            (PendingDialogKind::ImportSaveFolder, DialogOutcome::File(Some(folder))) => {
                self.import_kiu_saves(&[folder]);
            }
            (PendingDialogKind::ExportSave, DialogOutcome::File(Some(dest))) => {
                self.export_kiu_saves(&dest);
            }
            (PendingDialogKind::ExportSettingsPreset(scope), DialogOutcome::File(Some(mut dest))) => {
                if dest.extension().is_none() {
                    dest.set_extension("toml");
                }
                self.export_settings_preset(scope, &dest);
            }
            (PendingDialogKind::ImportSettingsPreset, DialogOutcome::File(Some(path))) => {
                self.import_settings_preset(&path);
            }
            (PendingDialogKind::ImportModArchive, DialogOutcome::File(Some(path)))
            | (PendingDialogKind::ImportModFolder, DialogOutcome::File(Some(path))) => {
                if let Some(data_dir) = self.data_dir.clone() {
                    let program_id = self.active_mod_program_id();
                    self.menus.mods.notice = None;
                    self.menus.mods.worker.start_local_import(data_dir, program_id, path);
                }
            }
            (PendingDialogKind::ImportVoicePack, DialogOutcome::File(Some(path))) => {
                if let Some(data_dir) = self.data_dir.clone() {
                    let program_id = self.active_mod_program_id();
                    let primary_rom = self
                        .game
                        .as_ref()
                        .map(|g| g.path.clone())
                        .or_else(|| self.settings.rom_path.clone());
                    self.menus.voice_pack.notice = None;
                    self.menus.voice_pack.pending_delete = None;
                    self.menus.voice_pack.worker.start_import(
                        data_dir,
                        program_id,
                        primary_rom,
                        path,
                    );
                } else {
                    self.menus.voice_pack.notice =
                        Some((true, "No data directory configured.".to_owned()));
                }
            }
            (PendingDialogKind::SelectKiuRom, DialogOutcome::File(Some(path))) => {
                self.launch_kiu_path(path, false, true);
            }
            (PendingDialogKind::ChangeRom, DialogOutcome::File(Some(path))) => {
                let jp_voices = self.settings.voice_language == VoiceLanguage::Japanese;
                match prepare_kiu_rom(&path, self.data_dir.as_deref(), jp_voices) {
                    Ok((title, code_bytes, modded, text_hash)) => {
                        self.stop_active_game();
                        self.menus.settings_open = false;
                        self.launch_kiu_prepared(
                            path,
                            title,
                            code_bytes,
                            modded,
                            text_hash,
                            false,
                            true,
                        );
                    }
                    Err(notice) if self.game.is_some() => {
                        self.menus.message = Some(format!(
                            "{}\n\n{}",
                            notice.heading,
                            notice.paragraphs.join("\n")
                        ));
                    }
                    Err(notice) => {
                        self.kiu_launcher = KiuLauncher::NeedsRom {
                            notice: Some(notice),
                            hovered_file: false,
                        };
                    }
                }
            }
            (PendingDialogKind::ChooseFolder, DialogOutcome::File(Some(folder))) => {
                self.settings.games = Some(folder.clone());
                self.settings.save();
                self.library.scan(&folder);
            }
            (PendingDialogKind::ChooseCameraPicture, DialogOutcome::File(Some(file))) => {
                self.settings.camera = CameraSource::Picture;
                self.settings.camera_picture = Some(file);
                self.apply_settings();
            }
            (PendingDialogKind::ChooseBackground, DialogOutcome::File(Some(file))) => {
                self.settings.background = Some(file);
                self.settings.save();
            }
            (PendingDialogKind::ChooseFont, DialogOutcome::File(Some(file))) => {
                let name = file.file_name().map_or_else(|| file.display().to_string(), |n| n.to_string_lossy().into_owned());
                match zakuro_core::services::shared_font::check_font_file(&file) {
                    Ok(draws) => {
                        log::info!("font for the game's text set to {} ({draws})", file.display());
                        self.settings.font_path = Some(file);
                        self.apply_settings();
                        self.menus.toast = Some((format!("{name} will draw the game's text after a restart."), Instant::now()));
                    }
                    Err(why) => {
                        log::warn!("font {} turned down: it {why}", file.display());
                        self.menus.message = Some(format!("{name} can't draw the game's text: it {why}."));
                    }
                }
            }
            _ => {}
        }
    }

    fn export_kiu_saves(&mut self, dest: &Path) {
        let Some(data_dir) = self.data_dir.clone() else {
            self.menus.save_notice = Some((true, "No data directory configured.".to_owned()));
            return;
        };
        let program_id = self.active_mod_program_id();
        match saves::export_to_dir_for(&data_dir, program_id, dest) {
            Ok(files) => {
                let n = files.len();
                let s = if n == 1 { "" } else { "s" };
                log::info!("kiu: exported {n} save file{s} to {}", dest.display());
                self.menus.save_notice = Some((
                    false,
                    format!("Exported {n} save file{s} ({}) to {}", files.join(", "), dest.display()),
                ));
            }
            Err(err) => {
                self.menus.save_notice = Some((true, err));
            }
        }
    }

    fn export_settings_preset(&mut self, scope: settings::PresetExportScope, dest: &Path) -> bool {
        let toml_text = match self.settings.export_preset_toml(scope) {
            Ok(text) => text,
            Err(err) => {
                self.menus.preset_notice = Some((true, err));
                return false;
            }
        };
        if let Some(parent) = dest.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = std::fs::create_dir_all(parent);
            }
        }
        match std::fs::write(dest, toml_text) {
            Ok(()) => {
                let name = dest
                    .file_name()
                    .map_or_else(|| dest.display().to_string(), |n| n.to_string_lossy().into_owned());
                let msg = format!("Exported {} preset to {}", scope.label(), dest.display());
                log::info!("kiu: {msg}");
                self.menus.preset_notice = Some((false, msg));
                self.menus.toast = Some((format!("Exported {} preset ({name}).", scope.label()), Instant::now()));
                true
            }
            Err(err) => {
                let msg = format!("Could not save preset to {}: {err}", dest.display());
                log::warn!("kiu: {msg}");
                self.menus.preset_notice = Some((true, msg));
                false
            }
        }
    }

    fn import_settings_preset(&mut self, path: &Path) {
        const MAX_PRESET_BYTES: u64 = 2 * 1024 * 1024;
        match std::fs::metadata(path) {
            Ok(meta) if meta.len() > MAX_PRESET_BYTES => {
                self.menus.preset_notice = Some((
                    true,
                    "Selected file is too large to be a settings preset (.toml).".to_owned(),
                ));
                return;
            }
            Err(err) => {
                self.menus.preset_notice = Some((
                    true,
                    format!("Could not read preset {}: {err}", path.display()),
                ));
                return;
            }
            Ok(_) => {}
        }
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) => {
                self.menus.preset_notice = Some((
                    true,
                    format!("Could not read preset as UTF-8 text: {err}"),
                ));
                return;
            }
        };
        match self.settings.import_preset_str(&text) {
            Ok(summary) => {
                self.apply_settings();
                let name = path
                    .file_name()
                    .map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
                let msg = format!("{summary} from {name}.");
                log::info!("kiu: {msg}");
                self.menus.preset_notice = Some((false, msg.clone()));
                self.menus.toast = Some((msg, Instant::now()));
            }
            Err(err) => {
                log::warn!("kiu: preset import failed ({}): {err}", path.display());
                self.menus.preset_notice = Some((true, err));
            }
        }
    }

    fn import_kiu_saves(&mut self, inputs: &[PathBuf]) {
        let Some(data_dir) = self.data_dir.clone() else {
            self.menus.save_notice = Some((true, "No data directory configured.".to_owned()));
            return;
        };
        let program_id = self.active_mod_program_id();
        // Validate BEFORE stopping the active game so an invalid selection never interrupts play.
        let source_files = match saves::collect_import_files_for(&data_dir, program_id, inputs) {
            Ok(files) => files,
            Err(err) => {
                log::warn!("kiu: save import validation failed: {err}");
                self.menus.save_notice = Some((true, err));
                return;
            }
        };
        let active_rom = self.game.as_ref().map(|g| g.path.clone());
        if active_rom.is_some() {
            // Stop the running game first so no save handle is held open while replacing live files.
            self.stop_active_game();
        }
        match saves::install_import_files_for(&data_dir, program_id, &source_files) {
            Ok(report) => {
                let n = report.files.len();
                let s = if n == 1 { "" } else { "s" };
                let backup_note = if report.backup_dir.is_some() {
                    " (previous save backed up)"
                } else {
                    ""
                };
                log::info!(
                    "kiu: imported {n} save file{s} ({:?}), backup={:?}",
                    report.files,
                    report.backup_dir
                );
                if let Some(rom_path) = active_rom {
                    self.menus.settings_open = false;
                    self.menus.menu_open = false;
                    self.menus.save_notice = Some((
                        false,
                        format!("Imported {n} save file{s}{backup_note} and reloaded game."),
                    ));
                    self.menus.toast = Some((
                        format!("Imported {n} save file{s} ({}) — reloading!", report.files.join(", ")),
                        Instant::now(),
                    ));
                    self.launch_kiu_path(rom_path, false, false);
                } else {
                    self.menus.save_notice = Some((
                        false,
                        format!("Imported {n} save file{s} ({}){backup_note}.", report.files.join(", ")),
                    ));
                }
            }
            Err(err) => {
                log::warn!("kiu: save import failed: {err}");
                self.menus.save_notice = Some((true, err));
                if let Some(rom_path) = active_rom {
                    self.launch_kiu_path(rom_path, false, false);
                }
            }
        }
    }

    fn stop_active_game(&mut self) {
        self.game = None;
        self.menu_hover.clear();
        self.gyro_pointer_on = false;
        self.gyro_pointer_tap_blocked = false;
        self.gyro_pointer.hide();
        self.gamepads.set_menu_pointer(false);
        self.gamepads.set_menu_dpad(false);
        self.keyboard.set_in_vehicle(false);
        if self.bindings_flying {
            self.bindings_flying = false;
            self.live_keys = self.settings.live_keys(false);
            self.live_pad = self.settings.live_pad(false);
            self.keyboard.swap_keys(self.live_keys.clone());
            self.gamepads.set_buttons(self.live_pad.clone());
            self.prompts_stale = true;
        }
        kiu_common::aot_overrides::reset_menu_hover_override_state();
        kiu_common::reset_60fps_runtime_state();
        kiu_common::set_together_active(false);
        kiu_common::set_movie_active(false);
        self.fmv_upscale_active = 0;
        if let Some(backend) = &mut self.backend {
            backend.set_fmv_upscale(0);
        }
        kiu_common::set_native_60fps_wanted(false);
        #[cfg(not(target_os = "horizon"))]
        {
            self.menus.achievements.rl_connected = false;
        }
        zakuro_gpu::set_dual_screen_active(self.active_secondary_screen().is_some());
        if let Some(window) = &self.window {
            window.set_window_icon(None);
        }
        if let Some(room) = &self.room {
            room.playing("", 0);
        }
        if let Some(audio) = &self.audio {
            audio.clear();
        }
        self.menus.menu_open = false;
        self.menus.options_open = false;
        #[cfg(not(target_os = "horizon"))]
        {
            self.menus.achievements_open = false;
        }
        self.set_mouse_aim(None);
        self.keyboard.release();
    }

    fn boot_kiu_system(
        &mut self,
        path: &Path,
        title: zakuro_fs::Title,
        preloaded_code: Option<(Vec<u8>, bool)>,
        loaded_aot: Option<zakuro_core::zakuro_aot::LoadedAot>,
    ) -> Result<(), String> {
        let t0 = Instant::now();
        self.game = None;
        if let Some(audio) = &self.audio {
            audio.clear();
        }
        self.dlp_guest = None;
        let program_id = title.program_id();
        let text_hash = preloaded_code
            .as_ref()
            .map(|(bytes, _)| zakuro_core::zakuro_aot::discover::Image::text_hash(&title.exheader, bytes))
            .unwrap_or_else(|| kiu_common::default_text_hash(program_id));
        let mut config = self.config();
        config.wireless_reboot = self.wireless_reboot.take();
        if self.kiu_mode {
            config.language = self.settings.language.clamp_for_kiu_program(program_id).code();
            let jp_voices = self.settings.voice_language == VoiceLanguage::Japanese;
            if let Some(overlay) = self
                .data_dir
                .as_deref()
                .and_then(|d| voice_pack::active_overlay_dir(d, program_id, jp_voices))
            {
                log::info!(
                    "voice_pack: layering Japanese (Undub) voice pack over {:016X}",
                    program_id
                );
                config.extra_mod_dirs.push(overlay);
            }
        }
        kiu_common::set_kiu_bss_shift_for_program(program_id);
        if !self.options.interpreter && self.settings.recompiled {
            #[cfg(not(target_os = "horizon"))]
            let skip_overrides = zakuro_core::lockstep::is_enabled();
            #[cfg(target_os = "horizon")]
            let skip_overrides = false;
            if skip_overrides {
                static WARNED: std::sync::Once = std::sync::Once::new();
                WARNED.call_once(|| {
                    log::warn!("lockstep verification enabled: skipping KIU native AOT overrides");
                });
                config.aot_overrides.clear();
                config.aot_plugin_state = None;
            } else {
                config.aot_overrides = kiu_common::overrides_for(program_id, text_hash).to_vec();
                config.aot_plugin_state = Some(kiu_common::default_plugin_state());
            }
            config.aot_hints = kiu_common::builtin_hints(program_id, text_hash);
        }
        let (record, clock, replay) = self.replay_and_clock(&mut config)?;
        let mut system = loader::load_preloaded(title, preloaded_code, config, None)
            .map_err(|error| format!("could not open {}, {error}", path.display()))?;
        if let Some(aot) = loaded_aot {
            system.set_aot(aot);
        }
        self.finish_starting_game(path, system, replay, record, clock)?;
        self.menus.kiu_program_id = Some(program_id);
        self.refresh_mods_ui();
        if self.options.profile {
            if let Some(game) = &mut self.game {
                game.system.enable_profiler();
            }
        }
        log::info!(
            "kiu: booted {} in {:.0}ms",
            path.display(),
            t0.elapsed().as_secs_f64() * 1000.0
        );
        Ok(())
    }

    fn replay_and_clock(
        &self,
        config: &mut Config,
    ) -> Result<(Option<PathBuf>, u64, Option<zakuro_core::replay::Replay>), String> {
        let record = std::env::var_os("ZAKURO_RECORD").map(PathBuf::from);
        let clock = zakuro_core::memory::config::host_clock();
        if record.is_some() {
            config.clock = Some(clock);
        }
        let replay = match std::env::var_os("ZAKURO_REPLAY").map(PathBuf::from) {
            Some(file) => {
                let replay = zakuro_core::replay::Replay::open(&file)
                    .map_err(|error| format!("could not read {}, {error}", file.display()))?;
                log::info!("playing back the inputs in {}", file.display());
                config.clock = Some(replay.clock());
                Some(replay)
            }
            None => None,
        };
        Ok((record, clock, replay))
    }

    fn finish_starting_game(
        &mut self,
        path: &Path,
        system: System,
        replay: Option<zakuro_core::replay::Replay>,
        record: Option<PathBuf>,
        clock: u64,
    ) -> Result<(), String> {
        let outdated = system.recompiled.as_ref().is_some_and(|code| code.outdated());
        let smdh = system.title.as_ref().and_then(|title| library::Smdh::parse(title.exefs_file("icon")?));
        let name = self
            .library
            .games
            .iter()
            .find(|game| game.path == path)
            .map(|game| game.name.clone())
            .or_else(|| smdh.as_ref().map(|smdh| smdh.name.clone()).filter(|name| !name.is_empty()))
            .or_else(|| path.file_stem().map(|stem| stem.to_string_lossy().into_owned()))
            .unwrap_or_default();
        let mut game = Running::new(system, path.to_owned(), name);
        // Set the window & taskbar icon from the user's own ROM:
        // - For Kid Icarus: Uprising, compose a crisp 256x256 icon from Pit's RomFS portrait
        //   and Chapter 1 Angel Land skybox (cached under `<data_dir>/cache/rom_icon_v2.png`).
        // - For other 3DS titles, fall back to the upscaled 48x48 SMDH icon.
        if game.is_kiu {
            let icon_rgba = self
                .data_dir
                .as_deref()
                .and_then(icon_upscale::load_cached_rom_icon)
                .or_else(|| {
                    let composed = game
                        .system
                        .title
                        .as_ref()
                        .and_then(hud_rom_assets::compose_kiu_rom_icon_from_title)
                        .or_else(|| {
                            smdh.as_ref()
                                .and_then(|s| icon_upscale::upscale_smdh_icon(&s.icon, library::ICON_SIZE as u32))
                        });
                    if let (Some(dir), Some((rgba, w, h))) = (self.data_dir.as_deref(), composed.as_ref()) {
                        icon_upscale::save_cached_rom_icon(dir, rgba, *w, *h);
                        icon_upscale::sync_linux_desktop_icon(&icon_upscale::cached_rom_icon_path(dir));
                    }
                    composed
                });
            if let Some((rgba, w, h)) = icon_rgba {
                android_bridge::set_task_icon(&rgba, w, h);
                if let Some(window) = &self.window {
                    let icon = winit::window::Icon::from_rgba(rgba, w, h).ok();
                    window.set_window_icon(icon);
                }
            } else if let Some(window) = &self.window {
                window.set_window_icon(None);
            }
        } else if let Some(smdh_icon) = smdh.as_ref().map(|s| &s.icon) {
            let side = library::ICON_SIZE as u32;
            let upscaled = icon_upscale::upscale_smdh_icon(smdh_icon, side);
            if let Some(window) = &self.window {
                let icon = match upscaled {
                    Some((rgba, w, h)) => winit::window::Icon::from_rgba(rgba, w, h).ok(),
                    None => winit::window::Icon::from_rgba(smdh_icon.clone(), side, side).ok(),
                };
                window.set_window_icon(icon);
            }
        } else if let Some(window) = &self.window {
            window.set_window_icon(None);
        }
        if game.is_kiu {
            kiu_common::reset_60fps_runtime_state();
            self.ensure_hud_preview_assets_for_rom(path);
            if self.ui_sfx_loaded_rom.as_deref() != Some(path) {
                if let Some((title, romfs)) = game
                    .system
                    .title
                    .as_ref()
                    .and_then(|t| t.romfs.as_ref().map(|r| (t, r)))
                {
                    let started = Instant::now();
                    match ui_sfx::UiSfxBank::load_from_romfs(title.image(), romfs) {
                        Ok(bank) => {
                            log::info!(
                                "ui_sfx: extracted {}/4 KIU menu SFX from ROM in {:.1} ms",
                                bank.loaded_count(),
                                started.elapsed().as_secs_f64() * 1000.0
                            );
                            self.ui_sfx_bank = bank;
                            self.ui_sfx_loaded_rom = Some(path.to_path_buf());
                            self.ui_sfx_extract_rx = None;
                        }
                        Err(err) => {
                            log::warn!("ui_sfx: ROM extraction skipped ({err})");
                            self.ui_sfx_loaded_rom = Some(path.to_path_buf());
                        }
                    }
                } else {
                    self.ensure_ui_sfx_for_rom(path);
                }
            }
            #[cfg(not(target_os = "horizon"))]
            self.ensure_achievement_portraits_for_rom(path);
        }
        if game.is_kiu && game.system.gpu.interpolating() {
            // Keep frame interpolation off in KIU menus; emulate() enables it automatically
            // during active TopOnly battles so 16:9 merged hubs never flicker.
            game.system.set_interpolation(false);
        } else if !game.is_kiu {
            let want_interp = wants_gpu_interpolation(
                self.settings.frame_interpolation,
                self.settings.fps_limit,
                false,
            );
            if game.system.gpu.interpolating() != want_interp {
                game.system.set_interpolation(want_interp);
            }
            game.system.set_interpolation_replay(want_interp && self.settings.fps_limit.is_high_fps());
        }
        self.replay_epoch = game.system.replay_epoch();
        self.replay_start = Instant::now();
        self.last_replay_rendered = None;
        self.next_present = Instant::now();
        game.replay = replay;
        if let Some(record) = record {
            match zakuro_core::replay::Recorder::create(&record, clock) {
                Ok(recorder) => {
                    log::info!("recording the inputs to {}", record.display());
                    game.recorder = Some(recorder);
                }
                Err(error) => log::warn!("could not record to {}, {error}", record.display()),
            }
        }
        if outdated {
            self.menus.message = Some(format!(
                "{} was recompiled by an older version of Zakuro. Recompile it again from the library to get the newest improvements.",
                game.name
            ));
        }
        #[cfg(not(target_os = "horizon"))]
        {
            self.menus.achievements.store.reset_session_casual();
            if game.system.cheats.iter().any(|cheat| cheat.enabled && !cheat.builtin) {
                self.menus.achievements.store.mark_session_casual("cheats");
            }
            self.menus.achievements.rl_connected = game.recomp_ach.is_active();
        }
        self.game = Some(game);
        self.last_applied_prompts = None;
        self.menus.mods.worker.romfs_restart_needed = false;
        self.menus.voice_pack.restart_needed = false;
        self.refresh_mods_ui();
        self.sync_gpu_flags();
        self.sync_hud_config();
        self.sync_button_prompts();
        let screens = self.screens();
        if let Some(backend) = &mut self.backend {
            backend.set_layout(screens);
        }
        // the new game's cameras see what the settings say, and it plays
        // in the room the player is in
        self.camera = None;
        self.apply_camera();
        self.link_room();
        self.menus.menu_open = false;
        self.keyboard.release();
        self.paused = false;
        self.next_frame = Instant::now();
        self.prune_extra_save_states();
        // ZAKURO_LOAD_SLOT=<1-9> goes straight on from that slot's state, for
        // runs nobody has to steer to the same spot
        if let Some(slot) = std::env::var("ZAKURO_LOAD_SLOT").ok().and_then(|slot| slot.parse().ok()).filter(|slot| (1..=9).contains(slot)) {
            self.menus.slot = slot;
            self.load_state();
        }
        Ok(())
    }

    /// starts the game at path, in place of any other.
    fn play(&mut self, path: &Path) -> Result<(), String> {
        if self.kiu_mode {
            let jp_voices = self.settings.voice_language == VoiceLanguage::Japanese;
            let (title, code_bytes, modded, text_hash) =
                prepare_kiu_rom(path, self.data_dir.as_deref(), jp_voices)
                    .map_err(|notice| format!("{}: {}", notice.heading, notice.paragraphs.join(" ")))?;
            let interpret = self.options.interpreter || !self.settings.recompiled;
            let loaded_aot = if !interpret && self.options.recompiled.is_none() {
                let program_id = title.program_id();
                let cache_path = kiu_cache_path(self.data_dir.as_deref(), program_id, text_hash);
                match load_kiu_aot_cache(&cache_path, program_id, text_hash) {
                    Some(loaded) => Some(loaded),
                    None => Some(compile_and_cache_kiu_aot(&title, &code_bytes, text_hash, &cache_path, None)?),
                }
            } else {
                None
            };
            self.kiu_launcher = KiuLauncher::Playing;
            return self.boot_kiu_system(path, title, Some((code_bytes, modded)), loaded_aot);
        }
        // the old game and what it holds on the GPU go first, its sound too
        self.game = None;
        if let Some(audio) = &self.audio {
            audio.clear();
        }
        // a Download Play guest goes with the game
        self.dlp_guest = None;
        let mut config = self.config();
        config.wireless_reboot = self.wireless_reboot.take();
        // the update, DLC and Download Play child found with the game in
        // the library
        if let Some(game) = self.library.games.iter().find(|game| game.path == path) {
            config.update = game.update.as_ref().map(|update| update.path.clone());
            config.dlc = game.dlc.iter().map(|dlc| dlc.path.clone()).collect();
            config.dlp_child = game.dlp_child.as_ref().map(|child| child.path.clone());
        }
        let (record, clock, replay) = self.replay_and_clock(&mut config)?;
        let system = loader::load(path, config).map_err(|error| format!("could not open {}, {error}", path.display()))?;
        self.finish_starting_game(path, system, replay, record, clock)
    }

    fn back_to_library(&mut self) {
        self.stop_active_game();
        if self.kiu_mode {
            self.kiu_launcher = KiuLauncher::NeedsRom { notice: None, hovered_file: false };
        }
    }

    fn in_kiu_land_battle(&self) -> bool {
        self.game.as_ref().is_some_and(|g| {
            g.is_kiu
                && !g.kiu.on_title
                && !self.paused
                && g.kiu.layout != zakuro_gpu::ScreenLayout::Pause
                && (g.game_mode == kiu_common::GAME_ON_FOOT
                    || g.game_mode == kiu_common::GAME_VEHICLE)
                && g.out_of_play <= IN_PLAY_QUIET
        })
    }

    fn in_kiu_battle(&self) -> bool {
        self.game.as_ref().is_some_and(|g| {
            g.is_kiu
                && !g.kiu.on_title
                && !self.paused
                && g.kiu.layout != zakuro_gpu::ScreenLayout::Pause
                && (g.game_mode != 0 || g.out_of_play <= IN_PLAY_QUIET)
        })
    }

    fn in_together_match_hud(&self) -> bool {
        self.game.as_ref().is_some_and(|g| {
            g.is_kiu
                && g.kiu.layout == zakuro_gpu::ScreenLayout::Together
                && g.kiu.together_sub == kiu_common::TOGETHER_SUB_MATCH_HUD
        })
    }

    fn toggle_together_match_team_bars(&mut self) -> bool {
        if !self.in_together_match_hud() {
            return false;
        }
        let Some(game) = &mut self.game else { return false };
        if game.kiu.toggle_pause_bottom() {
            if let Some(backend) = &mut self.backend {
                let (sub, flags) = game.kiu.effective_together_state();
                backend.set_together_state(sub, flags);
            }
            return true;
        }
        false
    }

    fn apply_land_camera_zoom_step(&mut self, wheel_dy: f32) {
        self.settings.land_camera_distance =
            step_land_camera_zoom(self.settings.land_camera_distance, wheel_dy);
        kiu_common::set_land_camera_distance(self.settings.land_camera_distance);
        self.zoom_save_deadline = Some(Instant::now() + Duration::from_millis(600));
        self.menus.toast = Some((
            format!("Land camera zoom: {:.0}%", self.settings.land_camera_distance * 100.0),
            Instant::now(),
        ));
    }

    fn apply_land_camera_zoom_cycle(&mut self) {
        self.settings.land_camera_distance =
            cycle_land_camera_zoom(self.settings.land_camera_distance);
        kiu_common::set_land_camera_distance(self.settings.land_camera_distance);
        self.zoom_save_deadline = Some(Instant::now() + Duration::from_millis(600));
        self.menus.toast = Some((
            format!("Land camera zoom: {:.0}%", self.settings.land_camera_distance * 100.0),
            Instant::now(),
        ));
    }

    fn key(&mut self, event: KeyEvent, consumed: bool) {
        let pressed = event.state == ElementState::Pressed;
        let PhysicalKey::Code(code) = event.physical_key else { return };
        if pressed && !consumed && self.menus.rebinding_pad.is_none() && self.menus.rebinding.is_none() {
            self.last_prompt_gamepad = false;
        }
        // Escape cancels controller rebinding; Backspace/Delete unbinds the slot.
        if pressed && self.menus.rebinding_pad.is_some() {
            if code == KeyCode::Escape {
                self.menus.rebinding_pad = None;
                return;
            }
            if matches!(code, KeyCode::Backspace | KeyCode::Delete) {
                if let Some(index) = self.menus.rebinding_pad.take() {
                    let flight = self.menus.rebind_flight;
                    if let Some((_, bound)) = self.settings.pad_for_mut(flight).all_mut().into_iter().nth(index) {
                        *bound = gilrs::Button::Unknown;
                    }
                    self.apply_settings();
                }
                return;
            }
        }
        // Interactive keyboard / multi-key combo rebinding: Escape cancels immediately;
        // holding multiple keys and releasing commits the chord (or tapping one key binds it singly).
        if self.menus.rebinding.is_some() {
            if pressed && code == KeyCode::Escape {
                self.menus.rebinding = None;
                self.menus.rebind_capture.clear();
                return;
            }
            if event.repeat {
                return;
            }
            let committed = if pressed {
                self.menus.rebind_capture.on_press(InputAtom::Key(code))
            } else {
                self.menus.rebind_capture.on_release(InputAtom::Key(code))
            };
            if let Some(bind) = committed {
                if let Some(index) = self.menus.rebinding.take() {
                    self.settings.keys_for_mut(self.menus.rebind_flight).rebind(index, bind);
                    self.apply_settings();
                }
            }
            return;
        }
        let keyboard_open = self.keyboard_open();
        let in_land = self.in_kiu_land_battle();
        self.keyboard.set_zoom_context(in_land);

        let mut next_keys = self.keyboard.held_keys().to_vec();
        if pressed && !next_keys.contains(&code) {
            next_keys.push(code);
        }
        let held_mouse = self.keyboard.held_mouse().to_vec();
        let atom = InputAtom::Key(code);
        let combo_matched = pressed
            && self.live_keys.matches_combo_held(
                atom,
                &next_keys,
                &held_mouse,
                self.modifiers,
                in_land,
            );
        let to_game = self.game.is_some()
            && !self.menus.menu_open
            && !self.menus.settings_open
            && !keyboard_open
            && !consumed
            && !self.gui.as_ref().is_some_and(Gui::wants_keyboard);

        // Unmodified single-key shortcuts must not fire when OS/overlay modifier combos
        // (such as NVIDIA App / ShadowPlay `Alt+F9` record, `Alt+F10` instant replay,
        // `Alt+F2` Ansel, `Alt+F1` screenshot, `Alt+Tab`, `Ctrl+Shift+Esc`, etc.) are pressed;
        // only explicit app modifier combos (`Alt+Enter`, `Cmd+Ctrl+F`, or user-bound combos)
        // take precedence.
        let no_mods = self.modifiers.is_empty();
        let no_cmd_mods = !self.modifiers.alt_key()
            && !self.modifiers.control_key()
            && !self.modifiers.super_key();

        if code == KeyCode::Tab
            && !event.repeat
            && !self.live_keys.binds_outside_together_match(KeyCode::Tab)
            && !combo_matched
            && !self.in_together_match_hud()
        {
            // fast forward while it is held (never during 3DS software keyboard typing, Together
            // matches, or OS switcher combos like Alt+Tab; release always clears it)
            self.fast_forward_key = pressed && no_cmd_mods && self.game.is_some() && !keyboard_open;
        }
        if pressed && to_game && in_land {
            let zoom_in = self.live_keys.camera_zoom_in.contains_atom(atom)
                && self.live_keys.is_active_held(
                    self.live_keys.camera_zoom_in,
                    &next_keys,
                    &held_mouse,
                    self.modifiers,
                    true,
                );
            let zoom_out = self.live_keys.camera_zoom_out.contains_atom(atom)
                && self.live_keys.is_active_held(
                    self.live_keys.camera_zoom_out,
                    &next_keys,
                    &held_mouse,
                    self.modifiers,
                    true,
                );
            if zoom_in || zoom_out {
                self.apply_land_camera_zoom_step(if zoom_in { 1.0 } else { -1.0 });
                if !event.repeat {
                    self.keyboard.key(event.physical_key, true);
                }
                return;
            }
        }
        if pressed && !event.repeat {
            if to_game
                && self.live_keys.toggle_bottom.contains_atom(atom)
                && self.live_keys.toggle_bottom.has_no_extra_cmd_modifiers(self.modifiers)
                && self.live_keys.is_active_held(
                    self.live_keys.toggle_bottom,
                    &next_keys,
                    &held_mouse,
                    self.modifiers,
                    in_land,
                )
            {
                if let Some(game) = &mut self.game {
                    if game.is_kiu {
                        game.toggle_bottom_pressed = true;
                    }
                }
            }
            if to_game
                && self.in_together_match_hud()
                && self.live_keys.toggle_team_bars.contains_atom(atom)
                && self.live_keys.toggle_team_bars.has_no_extra_cmd_modifiers(self.modifiers)
                && self.live_keys.is_active_held(
                    self.live_keys.toggle_team_bars,
                    &next_keys,
                    &held_mouse,
                    self.modifiers,
                    in_land,
                )
            {
                self.toggle_together_match_team_bars();
            }
            match code {
                // Escape answers the HUD "replace your Custom HUD?" question (in the settings UI)
                // and closes nothing.
                KeyCode::Escape if no_cmd_mods && self.menus.hud_replace_prompt.is_some() => return,
                // Escape inside the Changelog modal closes it first (returning to Title Screen or System tab).
                KeyCode::Escape if no_cmd_mods && self.menus.changelog_open => {
                    self.menus.changelog_open = false;
                    self.play_ui_sfx(ui_sfx::UiSfxKind::Back);
                    return;
                }
                // Escape inside the Achievements modal returns to the Escape pause menu.
                #[cfg(not(target_os = "horizon"))]
                KeyCode::Escape if no_cmd_mods && self.menus.achievements_open => {
                    self.menus.achievements_open = false;
                    self.play_ui_sfx(ui_sfx::UiSfxKind::Back);
                    return;
                }
                // Escape inside the expanded interactive HUD editor returns to the HUD settings tab.
                KeyCode::Escape if no_cmd_mods && self.menus.hud_editor_open => {
                    self.menus.hud_editor_open = false;
                    self.play_ui_sfx(ui_sfx::UiSfxKind::Back);
                    return;
                }
                // the settings/options page goes back to the menu or setup page it came from
                KeyCode::Escape
                    if no_cmd_mods && (self.menus.options_open || (self.kiu_mode && self.menus.settings_open)) =>
                {
                    self.menus.options_open = false;
                    self.menus.settings_open = false;
                    self.menus.hud_editor_open = false;
                    self.menus.rebinding = None;
                    self.menus.rebind_capture.clear();
                    self.menus.rebinding_pad = None;
                    self.play_ui_sfx(ui_sfx::UiSfxKind::Back);
                    if !self.menus_blocking_game() && !self.last_prompt_gamepad {
                        self.maybe_engage_battle_mouse_aim();
                    }
                    return;
                }
                KeyCode::Escape
                    if no_cmd_mods
                        && !self.menus.menu_open
                        && !keyboard_open
                        && self.game.as_ref().is_some_and(|g| g.is_kiu && g.kiu.how_to_play.is_some()) =>
                {
                    if let Some(game) = &mut self.game {
                        game.kiu.request_how_to_play_skip();
                    }
                    return;
                }
                KeyCode::Space | KeyCode::Enter | KeyCode::NumpadEnter
                    if no_cmd_mods
                        && !self.menus.menu_open
                        && !self.menus.settings_open
                        && !self.menus.options_open
                        && !keyboard_open
                        && !consumed
                        && self.game.as_ref().is_some_and(|g| g.is_kiu && g.kiu.how_to_play.is_some()) =>
                {
                    if let Some(game) = &mut self.game {
                        game.kiu.request_how_to_play_skip();
                    }
                    return;
                }
                KeyCode::Escape if no_cmd_mods && self.game.is_some() && !keyboard_open => {
                    self.menus.menu_open = !self.menus.menu_open;
                    self.play_ui_sfx(if self.menus.menu_open {
                        ui_sfx::UiSfxKind::Click
                    } else {
                        ui_sfx::UiSfxKind::Back
                    });
                    self.set_mouse_aim(None);
                    self.keyboard.release();
                    if !self.menus.menu_open && !self.last_prompt_gamepad {
                        self.maybe_engage_battle_mouse_aim();
                    }
                    return;
                }
                KeyCode::F1 if no_mods && !keyboard_open && !self.in_multiplayer_session() => {
                    self.paused = !self.paused;
                    log::info!("{}", if self.paused { "paused" } else { "resumed" });
                }
                KeyCode::KeyH
                    if no_cmd_mods
                        && !self.menus.menu_open
                        && !self.menus.settings_open
                        && !self.menus.options_open
                        && !keyboard_open
                        && !consumed
                        && !self.live_keys.binds(KeyCode::KeyH)
                        && !combo_matched
                        && !self.gui.as_ref().is_some_and(Gui::wants_keyboard) =>
                {
                    if let Some(game) = &mut self.game {
                        if game.is_kiu && game.kiu.toggle_pause_bottom() {
                            if let Some(backend) = &mut self.backend {
                                if game.kiu.layout == zakuro_gpu::ScreenLayout::Together {
                                    let (sub, flags) = game.kiu.effective_together_state();
                                    backend.set_together_state(sub, flags);
                                } else if game.kiu.layout == zakuro_gpu::ScreenLayout::UnifiedMenu {
                                    backend.set_unified_state(game.kiu.effective_unified_sub());
                                } else {
                                    backend.set_pause_state(game.kiu.effective_pause_sub());
                                }
                            }
                            self.play_ui_sfx(ui_sfx::UiSfxKind::Click);
                            return;
                        }
                    }
                }
                KeyCode::KeyV
                    if no_cmd_mods
                        && !self.menus.menu_open
                        && !self.menus.settings_open
                        && !self.menus.options_open
                        && !keyboard_open
                        && !consumed
                        && !self.live_keys.binds(KeyCode::KeyV)
                        && !combo_matched
                        && !self.gui.as_ref().is_some_and(Gui::wants_keyboard) =>
                {
                    if let Some(game) = &mut self.game {
                        if game.is_kiu && game.kiu.toggle_unified_mode() {
                            if let Some(backend) = &mut self.backend {
                                backend.set_unified_state(game.kiu.effective_unified_sub());
                            }
                            self.play_ui_sfx(ui_sfx::UiSfxKind::Click);
                            return;
                        }
                    }
                }
                KeyCode::Backspace
                    if no_cmd_mods
                        && !self.menus.menu_open
                        && !self.menus.settings_open
                        && !self.menus.options_open
                        && !self.menus.multiplayer_open
                        && !keyboard_open
                        && !consumed
                        && !self.live_keys.binds(KeyCode::Backspace)
                        && !combo_matched
                        && !self.gui.as_ref().is_some_and(Gui::wants_keyboard) =>
                {
                    if self.game.as_ref().is_some_and(|g| g.is_kiu && g.kiu.in_together_practice) {
                        self.trigger_practice_tab(82, 14);
                        return;
                    }
                }
                #[cfg(any(debug_assertions, feature = "dev-tools"))]
                KeyCode::F9 if no_mods && !keyboard_open => {
                    self.settings.layout = self.settings.layout.next();
                    self.settings.save();
                    self.apply_layout();
                }
                #[cfg(any(debug_assertions, feature = "dev-tools"))]
                KeyCode::F10 if no_mods && !keyboard_open && self.settings.layout.other_screen() != self.settings.layout => {
                    self.settings.layout = self.settings.layout.other_screen();
                    self.settings.save();
                    self.apply_layout();
                }
                KeyCode::F11 if no_mods => {
                    self.toggle_fullscreen();
                    return;
                }
                KeyCode::Enter
                    if self.modifiers.alt_key()
                        && !self.modifiers.control_key()
                        && !self.modifiers.super_key() =>
                {
                    self.toggle_fullscreen();
                    return;
                }
                KeyCode::KeyF if self.modifiers.super_key() && self.modifiers.control_key() => {
                    self.toggle_fullscreen();
                    return;
                }
                // mouse aim: 1 off, for menus, 2 for flying, 3 on foot
                KeyCode::Digit1 | KeyCode::Digit2 | KeyCode::Digit3
                    if no_cmd_mods
                        && self.game.is_some()
                        && !keyboard_open
                        && !self.menus.menu_open
                        && !self.live_keys.binds(code)
                        && !combo_matched =>
                {
                    let mode = match code {
                        KeyCode::Digit2 => Some(AimMode::Air),
                        KeyCode::Digit3 => Some(AimMode::Land),
                        _ => None,
                    };
                    self.manual_aim_off = mode.is_none();
                    self.pick_aim(mode);
                }
                KeyCode::F5 if no_mods && self.game.is_some() && !keyboard_open => self.save_state(),
                #[cfg(any(debug_assertions, feature = "dev-tools"))]
                KeyCode::F6
                    if no_mods
                        && !keyboard_open
                        && !self.overlay_open()
                        && !self.paused
                        && self.game.as_ref().is_some_and(|g| g.is_kiu) =>
                {
                    self.debug_step_kiu_segment(-1);
                }
                #[cfg(any(debug_assertions, feature = "dev-tools"))]
                KeyCode::F7
                    if no_mods
                        && !keyboard_open
                        && !self.overlay_open()
                        && !self.paused
                        && self.game.as_ref().is_some_and(|g| g.is_kiu) =>
                {
                    self.debug_step_kiu_segment(1);
                }
                KeyCode::F8 if no_mods && self.game.is_some() && !keyboard_open => self.load_state(),
                KeyCode::Delete
                    if no_cmd_mods
                        && !keyboard_open
                        && !self.overlay_open()
                        && !self.paused
                        && self.game.as_ref().is_some_and(|g| {
                            g.is_kiu
                                && g.kiu.layout == zakuro_gpu::ScreenLayout::FileSelect
                                && !g.kiu.file_modal
                        }) =>
                {
                    kiu_common::aot_overrides::request_file_select_delete();
                }
                _ => {}
            }
        }
        if self.game.as_ref().is_some_and(|g| g.is_kiu) {
            if let PhysicalKey::Code(code) = event.physical_key {
                if !self.live_keys.binds(code) && !combo_matched {
                    let btn = match code {
                        KeyCode::ArrowUp => Some(PadState::UP),
                        KeyCode::ArrowDown => Some(PadState::DOWN),
                        KeyCode::ArrowLeft => Some(PadState::LEFT),
                        KeyCode::ArrowRight => Some(PadState::RIGHT),
                        KeyCode::NumpadEnter => Some(PadState::A),
                        _ => None,
                    };
                    if let Some(btn) = btn {
                        if to_game || !pressed {
                            self.keyboard.set_menu_button(btn, pressed && to_game);
                        }
                    }
                }
            }
        }
        // letting go always gets through, so that no button stays held
        if to_game || !pressed {
            self.keyboard.key(event.physical_key, pressed);
        }
    }

    /// takes in the controllers' buttons, a binding waiting for one takes
    /// it, `Select` (Minus / View / Share in KIU mode) or `Mode` (Home) toggles
    /// the Pause/Settings overlay, and `PadNavigator` drives full UI navigation
    /// while any menu or settings overlay is open.
    fn poll_gamepads(&mut self) {
        let pressed = self.gamepads.poll();
        self.gamepads.refresh_suppressed();

        // Raw HID / gilrs reads bypass OS window focus; silently drain events & discard gyro
        // while unfocused so controller presses in another app/overlay never navigate our menus.
        if !self.focused {
            self.gamepads.discard_gyro_delta();
            self.pad_nav.reset_repeaters();
            self.screen_awake.on_focus_lost();
            return;
        }

        // While rebinding a controller button, pause PadNavigator completely so
        // the next button press binds cleanly to the selected slot.
        if self.menus.rebinding_pad.is_some() {
            self.screen_awake.update(true, !pressed.is_empty());
            self.pad_nav.reset_repeaters();
            if let Some(button) = pressed.into_iter().next() {
                if let Some(index) = self.menus.rebinding_pad.take() {
                    let flight = self.menus.rebind_flight;
                    self.settings.pad_for_mut(flight).rebind(index, button);
                    self.apply_settings();
                }
            }
            return;
        }

        let overlay_open = self.overlay_open();
        let keyboard_open = self.keyboard_open();
        let confirm_btn = if self.live_pad.a != gilrs::Button::Unknown {
            self.live_pad.a
        } else {
            gilrs::Button::East
        };
        let cancel_btn = if self.live_pad.b != gilrs::Button::Unknown {
            self.live_pad.b
        } else {
            gilrs::Button::South
        };

        let (up, down, left, right) = if overlay_open {
            self.gamepads.nav_directions()
        } else {
            (false, false, false, false)
        };
        let (ls_x, ls_y) = self.gamepads.left_stick(self.settings.pad_deadzone);
        let (rs_x, rs_y) = self.gamepads.right_stick(self.settings.pad_deadzone);
        let stick_active = ls_x.abs() > 0.25 || ls_y.abs() > 0.25 || rs_x.abs() > 0.25 || rs_y.abs() > 0.25;
        let pad_active = !pressed.is_empty() || up || down || left || right || stick_active;
        self.screen_awake.update(true, pad_active);
        if pad_active {
            self.gamepad_hid_cursor = true;
            self.last_prompt_gamepad = true;
        }
        self.sync_button_prompts();
        let mut nav_input = pad_nav::PadNavInput {
            up,
            down,
            left,
            right,
            scroll_y: if overlay_open { rs_y } else { 0.0 },
            ..Default::default()
        };

        for button in pressed {
            if (!keyboard_open || overlay_open)
                && (button == gilrs::Button::Mode
                    || (self.kiu_mode && button == gilrs::Button::Select && (self.game.is_some() || overlay_open)))
            {
                nav_input.toggle_menu = true;
            } else if overlay_open {
                if button == gilrs::Button::LeftTrigger {
                    nav_input.prev_tab = true;
                } else if button == gilrs::Button::RightTrigger {
                    nav_input.next_tab = true;
                } else if button == confirm_btn {
                    nav_input.confirm = true;
                } else if button == cancel_btn {
                    nav_input.cancel = true;
                } else if button == gilrs::Button::North {
                    nav_input.show_tip = true;
                }
            } else if button != gilrs::Button::Unknown
                && !keyboard_open
                && self.in_kiu_land_battle()
                && (button == self.live_pad.camera_zoom_in
                    || button == self.live_pad.camera_zoom_out
                    || button == self.live_pad.camera_zoom_cycle)
            {
                if button == self.live_pad.camera_zoom_cycle {
                    self.apply_land_camera_zoom_cycle();
                } else if button == self.live_pad.camera_zoom_in {
                    self.apply_land_camera_zoom_step(1.0);
                } else {
                    self.apply_land_camera_zoom_step(-1.0);
                }
            } else if button != gilrs::Button::Unknown
                && button == self.live_pad.toggle_team_bars
                && self.in_together_match_hud()
            {
                self.toggle_together_match_team_bars();
            } else if button == gilrs::Button::RightThumb
                && self.live_pad.free_camera != gilrs::Button::RightThumb
                && self.live_pad.center_camera != gilrs::Button::RightThumb
                && self.live_pad.camera_zoom_in != gilrs::Button::RightThumb
                && self.live_pad.camera_zoom_out != gilrs::Button::RightThumb
                && self.live_pad.camera_zoom_cycle != gilrs::Button::RightThumb
                && self.live_pad.dodge != gilrs::Button::RightThumb
                && !((self.settings.pad_sprint_mode.is_dedicated()
                    || self.settings.air_manual_barrel_roll)
                    && self.live_pad.sprint == gilrs::Button::RightThumb)
            {
                if let Some(game) = &mut self.game {
                    if game.is_kiu && self.layout == Screens::Auto {
                        game.toggle_bottom_pressed = true;
                    }
                }
            }
        }

        let nav_ctx = pad_nav::PadNavContext {
            game_running: self.game.is_some(),
            kiu_mode: self.kiu_mode,
            menu_open: self.menus.menu_open,
            settings_open: self.menus.settings_open,
            options_open: self.menus.options_open,
            subwindow_open: self.menus.changelog_open
                || self.menus.hud_editor_open
                || self.menus.cheats_open
                || self.menus.multiplayer_open
                || {
                    #[cfg(not(target_os = "horizon"))]
                    {
                        self.menus.achievements_open
                    }
                    #[cfg(target_os = "horizon")]
                    {
                        false
                    }
                },
            multiplayer_tabs_active: self.menus.multiplayer_open
                && self.room.is_none()
                && self.room_connecting.is_none(),
            message_open: self.menus.message.is_some(),
            dialog_open: self.menus.hud_replace_prompt.is_some() || self.menus.backend_trial.is_some(),
            popup_open: self.gui.as_ref().is_some_and(Gui::any_popup_open),
            rebinding_pad: false,
            rebinding_key: self.menus.rebinding.is_some(),
            current_tab: self.menus.settings_tab,
        };
        let nav_out = self.pad_nav.update(nav_input, nav_ctx, Instant::now());

        for command in nav_out.commands {
            match command {
                pad_nav::PadNavCommand::OpenMenu => {
                    self.menus.menu_open = true;
                    self.menus.options_open = false;
                    self.menus.hud_editor_open = false;
                    #[cfg(not(target_os = "horizon"))]
                    {
                        self.menus.achievements_open = false;
                    }
                    if self.kiu_mode {
                        self.menus.settings_open = false;
                    }
                    self.set_mouse_aim(None);
                    self.keyboard.release();
                    self.play_ui_sfx(ui_sfx::UiSfxKind::Click);
                }
                pad_nav::PadNavCommand::CloseAll => {
                    self.menus.menu_open = false;
                    self.menus.options_open = false;
                    self.menus.settings_open = false;
                    self.menus.hud_editor_open = false;
                    self.menus.changelog_open = false;
                    self.menus.cheats_open = false;
                    self.menus.multiplayer_open = false;
                    self.menus.message = None;
                    self.menus.report = None;
                    #[cfg(not(target_os = "horizon"))]
                    {
                        self.menus.achievements_open = false;
                    }
                    self.menus.rebinding = None;
                    self.menus.rebind_capture.clear();
                    self.menus.rebinding_pad = None;
                    self.set_mouse_aim(None);
                    self.keyboard.release();
                    self.gamepads.suppress_held_until_released();
                    self.gamepads.discard_gyro_delta();
                    self.play_ui_sfx(ui_sfx::UiSfxKind::Back);
                }
                pad_nav::PadNavCommand::DismissMessage => {
                    self.menus.message = None;
                    self.menus.report = None;
                    self.play_ui_sfx(ui_sfx::UiSfxKind::Back);
                }
                pad_nav::PadNavCommand::CloseSettings => {
                    self.menus.options_open = false;
                    self.menus.settings_open = false;
                    self.menus.hud_editor_open = false;
                    self.menus.changelog_open = false;
                    self.menus.rebinding = None;
                    self.menus.rebind_capture.clear();
                    self.menus.rebinding_pad = None;
                    self.play_ui_sfx(ui_sfx::UiSfxKind::Back);
                }
                pad_nav::PadNavCommand::CloseSubwindow => {
                    if self.menus.changelog_open {
                        self.menus.changelog_open = false;
                    } else if self.menus.hud_editor_open {
                        self.menus.hud_editor_open = false;
                    } else {
                        #[cfg(not(target_os = "horizon"))]
                        if self.menus.achievements_open {
                            self.menus.achievements_open = false;
                        } else {
                            self.menus.cheats_open = false;
                            self.menus.multiplayer_open = false;
                        }
                        #[cfg(target_os = "horizon")]
                        {
                            self.menus.cheats_open = false;
                            self.menus.multiplayer_open = false;
                        }
                    }
                    self.play_ui_sfx(ui_sfx::UiSfxKind::Back);
                }
                pad_nav::PadNavCommand::CancelKeyRebind => {
                    self.menus.rebinding = None;
                    self.menus.rebind_capture.clear();
                    self.play_ui_sfx(ui_sfx::UiSfxKind::Back);
                }
                pad_nav::PadNavCommand::OpenSettings(tab) => {
                    self.menus.settings_tab = tab;
                    self.menus.tab_anim = 1.0;
                    if self.kiu_mode {
                        self.menus.settings_open = true;
                    } else {
                        self.menus.options_open = true;
                    }
                    self.menus.rebinding = None;
                    self.menus.rebind_capture.clear();
                    self.menus.rebinding_pad = None;
                    self.play_ui_sfx(ui_sfx::UiSfxKind::Click);
                }
                pad_nav::PadNavCommand::SelectTab { tab, dir } => {
                    self.menus.tab_dir = dir;
                    self.menus.settings_tab = tab;
                    self.menus.tab_anim = 0.0;
                    self.menus.rebinding = None;
                    self.menus.rebind_capture.clear();
                    self.menus.rebinding_pad = None;
                    self.play_ui_sfx(ui_sfx::UiSfxKind::Click);
                }
                pad_nav::PadNavCommand::CycleMpTab { dir } => {
                    self.menus.mp_ui.cycle_tab(dir);
                    self.play_ui_sfx(ui_sfx::UiSfxKind::Click);
                }
            }
        }

        let now_open = self.overlay_open();
        if let Some(gui) = &mut self.gui {
            if !now_open {
                if (self.overlay_was_open || overlay_open) && !keyboard_open {
                    gui.clear_pad_nav();
                }
            } else {
                if nav_out.reset_focus {
                    gui.request_initial_focus();
                } else if nav_out.engaged {
                    gui.set_pad_focus_visible(true);
                }
                if !nav_out.events.is_empty() {
                    gui.queue_pad_events(nav_out.events);
                }
                if nav_out.scroll_delta.abs() > 0.01 {
                    gui.queue_pad_scroll(nav_out.scroll_delta);
                }
                if nav_out.toggle_tip {
                    gui.queue_pad_tip_toggle();
                }
            }
        }
        self.overlay_was_open = now_open;
    }

    fn overlay_open(&self) -> bool {
        self.menus.menu_open
            || self.menus.settings_open
            || self.menus.options_open
            || self.menus.hud_editor_open
            || self.menus.changelog_open
            || self.menus.cheats_open
            || self.menus.multiplayer_open
            || self.menus.message.is_some()
            || self.menus.backend_trial.is_some()
            || {
                #[cfg(not(target_os = "horizon"))]
                {
                    self.menus.achievements_open
                }
                #[cfg(target_os = "horizon")]
                {
                    false
                }
            }
    }

    fn keyboard_open(&self) -> bool {
        self.game.as_ref().is_some_and(|game| game.system.keyboard_request().is_some())
    }

    /// Shows or hides Android's native soft keyboard (Gboard / SwiftKey / SwypeType)
    /// whenever either the 3DS `swkbd` applet OR any `egui::TextEdit` (Cheats, Nickname,
    /// Multiplayer room fields, etc.) has keyboard focus.
    fn sync_android_ime(&mut self) {
        if !cfg!(target_os = "android") {
            return;
        }
        if android_bridge::take_ime_dismissed() {
            self.android_ime_open = false;
            self.android_ime_focus = None;
            self.android_ime_dismissed = true;
            if !self.keyboard_open() {
                if let Some(gui) = &self.gui {
                    gui.surrender_focus();
                }
            }
            return;
        }
        let focused_id = self.gui.as_ref().and_then(Gui::focused_id);
        let want = self.keyboard_open() || self.gui.as_ref().is_some_and(Gui::wants_keyboard);
        if !want {
            self.android_ime_dismissed = false;
        }
        if self.android_ime_dismissed {
            return;
        }
        if want != self.android_ime_open {
            self.android_ime_open = want;
            self.android_ime_focus = if want { focused_id } else { None };
            android_bridge::set_soft_keyboard_visible(want);
        } else if want && focused_id != self.android_ime_focus {
            self.android_ime_focus = focused_id;
            android_bridge::set_soft_keyboard_visible(true);
        }
    }

    /// whether an active or connecting multiplayer room is locking out cheats/save states/pause.
    fn in_multiplayer_session(&self) -> bool {
        self.room.is_some() || self.room_connecting.is_some()
    }

    fn menus_blocking_game(&self) -> bool {
        self.menus.menu_open
            || self.menus.settings_open
            || self.menus.options_open
            || self.menus.hud_editor_open
            || self.menus.changelog_open
            || self.menus.cheats_open
            || self.menus.multiplayer_open
            || self.menus.backend_trial.is_some()
            || {
                #[cfg(not(target_os = "horizon"))]
                {
                    self.menus.achievements_open
                }
                #[cfg(target_os = "horizon")]
                {
                    false
                }
            }
            || self.keyboard_open()
    }

    /// Engages mouse/trackpad aim on-demand when in KIU battle (e.g. a Steam Deck or
    /// windowed gamepad user touches the trackpad or clicks the mouse mid-battle)
    /// without disabling controller sticks, gyro, triggers, or buttons.
    fn maybe_engage_battle_mouse_aim(&mut self) {
        if self.keyboard.aiming()
            || self.manual_aim_off
            || !self.focused
            || self.paused
            || self.menus_blocking_game()
            || !self.game.as_ref().is_some_and(|g| g.is_kiu)
            || (self.layout == Screens::Auto
                && self.game.as_ref().is_some_and(|g| {
                    g.is_kiu && !g.kiu.is_active_play_layout()
                }))
        {
            return;
        }
        let battle_mode = self.keyboard.game_aim_mode().or_else(|| {
            self.game
                .as_ref()
                .filter(|g| g.out_of_play <= IN_PLAY_QUIET)
                .and_then(|g| match g.game_mode {
                    input::GAME_ON_FOOT | input::GAME_VEHICLE => Some(AimMode::Land),
                    input::GAME_FLYING => Some(AimMode::Air),
                    _ => None,
                })
        });
        if let Some(battle_mode) = battle_mode {
            self.set_mouse_aim(Some(battle_mode));
        }
    }

    /// Unconditionally releases every input channel a mouse button could have activated
    /// when pressed (explicit `Keys` bind, bottom-screen touch, fire, menu Cancel `B`,
    /// stylus, middle-click, or tilt), so a mid-click screen or aim-mode transition
    /// (such as clicking Pause -> Exit Chapter on the pulled-up bottom screen) can
    /// never leave a touch or button stuck held down on the next menu.
    fn release_mouse_button(&mut self, button: MouseButton) {
        let mb = MouseBind::from_winit(button);
        self.keyboard.mouse_bind(mb, false);
        match button {
            MouseButton::Left => {
                self.keyboard.fire(false);
                self.touch_drag_captured = false;
                if self.mouse_down {
                    self.mouse_down = false;
                    self.touch();
                } else {
                    self.keyboard.touch(None);
                }
            }
            MouseButton::Right => {
                self.keyboard.set_menu_button(PadState::B, false);
                self.keyboard.stylus(false);
                if self.tilting_from.take().is_some() {
                    self.tilt();
                }
            }
            MouseButton::Middle => {
                self.keyboard.mouse_button(PadState::DOWN, false);
            }
            MouseButton::Back => {
                self.keyboard.set_menu_button(PadState::B, false);
            }
            _ => {}
        }
    }

    /// If the user hid `ScreenLayout::UnifiedMenu`'s interactive deck via `H` (Peek Top),
    /// a left click anywhere on the game viewport cleanly restores the deck and consumes
    /// that click so hidden buttons cannot be accidentally activated.
    fn restore_hidden_unified_menu(&mut self) -> bool {
        let Some(game) = &mut self.game else { return false };
        if game.is_kiu
            && game.kiu.layout == zakuro_gpu::ScreenLayout::UnifiedMenu
            && game.kiu.unified_hidden
        {
            game.kiu.unified_hidden = false;
            let sub = game.kiu.effective_unified_sub();
            if let Some(backend) = &mut self.backend {
                backend.set_unified_state(sub);
            }
            self.play_ui_sfx(ui_sfx::UiSfxKind::Click);
            return true;
        }
        false
    }

    /// whether the pointer is busy with something other than the game.
    fn pointer_taken(&self, consumed: bool) -> bool {
        consumed || self.game.is_none() || self.menus_blocking_game() || self.gui.as_ref().is_some_and(Gui::wants_pointer)
    }

    /// changes the mouse aim mode and says so.
    fn pick_aim(&mut self, mode: Option<AimMode>) {
        self.set_mouse_aim(mode);
        let said = match mode {
            Some(AimMode::Air) => "Mouse aim: flying",
            Some(AimMode::Land) => "Mouse aim: on foot",
            None => "Mouse aim off",
        };
        self.menus.toast = Some((said.to_owned(), Instant::now()));
    }

    /// Active mouse/pointer aim sensitivity and axis inversion for the current Air/Land mode.
    fn mouse_aim_params(&self) -> (f32, bool, bool) {
        match self.keyboard.aim_mode() {
            Some(AimMode::Air) => (
                self.settings.air_aim_speed,
                self.settings.invert_air_aim_x,
                self.settings.invert_air_aim_y,
            ),
            _ => (
                self.settings.land_aim_speed,
                self.settings.invert_land_aim_x,
                self.settings.invert_land_aim_y,
            ),
        }
    }

    /// mouse aim: the mouse drags the stylus with the pointer hidden and held
    /// in the window, the left button fires. Absolute pointers (Wii Remote IR /
    /// DolphinBar, Steam Input Mouse Region, tablets) keep `CursorGrabMode::None`
    /// with the cursor hidden so X11/Wayland/Gamescope never freeze `CursorMoved`.
    fn set_mouse_aim(&mut self, mode: Option<AimMode>) {
        let on = mode.is_some();
        let was_aiming = self.keyboard.aiming();
        self.pending_cursor_warp = None;
        self.keyboard.set_aim(mode);
        if on {
            self.mouse_down = false;
            self.keyboard.touch(None);
            self.keyboard.clear_menu_buttons();
        } else if was_aiming {
            self.mouse_down = false;
            self.keyboard.touch(None);
        }
        let grab = preferred_cursor_grab_mode(on, self.absolute_pointer_aim, cfg!(target_os = "windows"));
        let want_grab = grab != CursorGrabMode::None;
        if let Some(window) = &self.window {
            let mut ok = window.set_cursor_grab(grab).is_ok();
            if !ok && grab == CursorGrabMode::Locked {
                ok = window.set_cursor_grab(CursorGrabMode::Confined).is_ok();
            }
            #[cfg(target_os = "windows")]
            if ok && grab == CursorGrabMode::Confined {
                let size = window.inner_size();
                if size.width > 32 && size.height > 32 {
                    let cx = (size.width / 2) as f32;
                    let cy = (size.height / 2) as f32;
                    let target = winit::dpi::PhysicalPosition::new(cx as f64, cy as f64);
                    if window.set_cursor_position(target).is_ok() {
                        self.pending_cursor_warp = Some((cx, cy));
                        self.cursor = (cx, cy);
                    }
                }
            }
            self.cursor_grab_pending = want_grab && (!ok || !self.cursor_inside);
            self.last_grab_check = Instant::now();
        } else {
            self.cursor_grab_pending = want_grab;
        }
        self.sync_cursor_visibility();
    }

    /// Re-asserts a locked/confined cursor grab after pointer entry, click, focus return,
    /// resize, or OS clip loss. On Wayland, bounces through `CursorGrabMode::None` first so
    /// `winit`'s backend does not skip re-locking when its cached grab mode is already `Locked`.
    /// On Windows, re-applies the target mode directly so there is never an unlocked gap.
    fn reapply_cursor_grab(&mut self) {
        let Some(window) = &self.window else { return };
        let want = preferred_cursor_grab_mode(
            self.keyboard.aiming(),
            self.absolute_pointer_aim,
            cfg!(target_os = "windows"),
        );
        if want == CursorGrabMode::None {
            self.cursor_grab_pending = false;
            return;
        }
        #[cfg(not(target_os = "windows"))]
        let _ = window.set_cursor_grab(CursorGrabMode::None);
        let mut ok = window.set_cursor_grab(want).is_ok();
        if !ok && want == CursorGrabMode::Locked {
            ok = window.set_cursor_grab(CursorGrabMode::Confined).is_ok();
        }
        self.cursor_grab_pending = !ok;
        self.last_grab_check = Instant::now();
    }

    /// Synchronizes OS cursor visibility with active mouse aim, menu/pause overlays,
    /// and active gamepad gameplay (#49) without locking/grabbing the cursor when
    /// playing on a controller.
    fn sync_cursor_visibility(&mut self) {
        let kiu_paused = self.game.as_ref().is_some_and(|g| {
            g.is_kiu && g.kiu.layout == zakuro_gpu::ScreenLayout::Pause
        });
        let in_battle = self.game.as_ref().is_some_and(|g| {
            g.is_kiu
                && !g.kiu.on_title
                && g.out_of_play <= IN_PLAY_QUIET
                && g.game_mode != 0
        });
        let overlay_open = self.menus_blocking_game() || self.overlay_open();
        let playing_game = self.game.is_some() && !self.paused;
        let hide = should_hide_cursor(
            self.keyboard.aiming(),
            self.focused,
            playing_game,
            kiu_paused,
            overlay_open,
            self.gamepads.is_active(),
            in_battle,
            self.gamepad_hid_cursor,
            self.manual_aim_off,
        );
        let want_visible = !hide;
        if want_visible != self.cursor_visible {
            if let Some(window) = &self.window {
                window.set_cursor_visible(want_visible);
            }
            self.cursor_visible = want_visible;
        }
    }

    /// Maps the current window cursor coordinate into 3DS bottom-screen touch pixels
    /// (`0..=319`, `0..=239`), respecting Stereo 3D SBS / Half-SBS pointer unmapping,
    /// merged 16:9 KIU layouts, aspect ratios, and integer scaling.
    fn map_cursor_to_bottom_touch(&self) -> Option<(u16, u16)> {
        self.map_window_to_bottom_touch(self.cursor)
    }

    /// Where on the bottom screen a window position (physical pixels) lands, if on it.
    fn map_window_to_bottom_touch(&self, pos: (f32, f32)) -> Option<(u16, u16)> {
        let window = self.window.as_ref()?;
        let size = window.inner_size();
        let (win_w, win_h, cursor_x, cursor_y) =
            zakuro_gpu::stereo_unmap_pointer(size.width, size.height, self.settings.stereo(), pos.0, pos.1);
        self.map_eye_to_bottom_touch(win_w, win_h, cursor_x, cursor_y)
    }

    /// Where on the bottom screen a single-eye physical position `(cursor_x, cursor_y)` in an
    /// `(eye_w, eye_h)` eye viewport lands, if on it.
    fn map_eye_to_bottom_touch(
        &self,
        eye_w: u32,
        eye_h: u32,
        cursor_x: f32,
        cursor_y: f32,
    ) -> Option<(u16, u16)> {
        let eff_w = self.effective_top_width();
        if let Some(game) = &self.game {
            if game.is_kiu && self.layout == Screens::Auto {
                return game.kiu.touch(
                    eye_w,
                    eye_h,
                    eff_w,
                    self.settings.integer_scale,
                    cursor_x,
                    cursor_y,
                );
            }
        }
        let (_, bottom) = layout(eye_w, eye_h, self.screens(), eff_w, self.settings.integer_scale);
        let bottom = bottom?;
        let x = cursor_x - bottom.x;
        let y = cursor_y - bottom.y;
        let inside = x >= 0.0 && y >= 0.0 && x < bottom.width && y < bottom.height;
        inside.then(|| {
            (
                ((x / bottom.width) * 320.0).clamp(0.0, 319.0) as u16,
                ((y / bottom.height) * 240.0).clamp(0.0, 239.0) as u16,
            )
        })
    }

    /// touches the bottom screen while the button is down over it.
    /// When a drag started inside `UnifiedMenu`'s interactive deck, clamps to the
    /// deck edges so scrollbars, sliders, and 3D Idol spin pads never drop mid-drag.
    fn touch(&mut self) {
        let hit = if !self.mouse_down {
            None
        } else if let Some(direct) = self.map_cursor_to_bottom_touch() {
            Some(direct)
        } else if self.touch_drag_captured {
            self.map_cursor_to_unified_touch_clamped()
        } else {
            None
        };
        self.keyboard.touch(hit);
    }

    fn map_cursor_to_unified_touch_clamped(&self) -> Option<(u16, u16)> {
        let game = self.game.as_ref()?;
        if !game.is_kiu || self.layout != Screens::Auto || game.kiu.layout != zakuro_gpu::ScreenLayout::UnifiedMenu {
            return None;
        }
        let window = self.window.as_ref()?;
        let size = window.inner_size();
        let (win_w, win_h, cursor_x, cursor_y) = zakuro_gpu::stereo_unmap_pointer(
            size.width,
            size.height,
            self.settings.stereo(),
            self.cursor.0,
            self.cursor.1,
        );
        kiu_common::touch_on_unified_clamped(
            win_w,
            win_h,
            self.effective_top_width(),
            self.settings.integer_scale,
            game.kiu.effective_unified_sub(),
            cursor_x,
            cursor_y,
        )
    }

    /// tilts the console while the right button is held, toward where the
    /// pointer went and by how far, as Citra's motion emulation does,
    /// which titles were tried with. letting go stands it upright again.
    fn tilt(&mut self) {
        // radians a pixel, and the furthest it goes, a quarter turn
        const PER_PIXEL: f32 = 0.01;
        let tilt = match (self.tilting_from, &self.window) {
            (Some((x, y)), Some(window)) => {
                let scale = window.scale_factor() as f32;
                let (dx, dy) = ((self.cursor.0 - x) / scale, (self.cursor.1 - y) / scale);
                let distance = dx.hypot(dy);
                let angle = (distance * PER_PIXEL).min(std::f32::consts::FRAC_PI_2);
                if distance > 0.0 { [dx / distance * angle, dy / distance * angle] } else { [0.0; 2] }
            }
            _ => [0.0; 2],
        };
        self.keyboard.tilt(tilt);
    }

    /// Picks the highest-refresh native video mode on the current monitor for exclusive fullscreen.
    #[cfg(not(any(target_os = "macos", target_os = "android")))]
    fn best_exclusive_mode(window: &Window) -> Option<winit::monitor::VideoModeHandle> {
        let monitor = window.current_monitor().or_else(|| window.primary_monitor())?;
        let mon_size = safe_monitor_size(&monitor)?;
        monitor.video_modes().max_by_key(|m| {
            let s = m.size();
            let native = u8::from(s == mon_size);
            let pixels = (s.width as u64) * (s.height as u64);
            (native, pixels, m.refresh_rate_millihertz(), m.bit_depth())
        })
    }

    /// Computes a windowed inner size that fits comfortably within the current monitor,
    /// preventing oversized or zero-sized windows when returning from fullscreen.
    fn clamped_window_size(&self, window: &Window) -> winit::dpi::Size {
        let sf = window.scale_factor().max(1.0);
        let desired = self.window_size().to_logical::<f64>(sf);
        let mut w = desired.width.max(400.0);
        let mut h = desired.height.max(240.0);
        if let Some(monitor) = window.current_monitor().or_else(|| window.primary_monitor()) {
            if let Some(phys) = safe_monitor_size(&monitor) {
                let mon = phys.to_logical::<f64>(monitor.scale_factor().max(1.0));
                let max_w = (mon.width * 0.90).max(400.0);
                let max_h = (mon.height * 0.88).max(240.0);
                let shrink = (max_w / w).min(max_h / h).min(1.0);
                w = (w * shrink).round().max(400.0);
                h = (h * shrink).round().max(240.0);
            }
        }
        winit::dpi::LogicalSize::new(w, h).into()
    }

    fn apply_window_mode(&mut self, mode: WindowMode) {
        if self.active_window_mode == mode {
            return;
        }
        #[cfg(target_os = "android")]
        {
            self.active_window_mode = mode;
        }
        #[cfg(not(target_os = "android"))]
        {
            let Some(window) = &self.window else { return };
        let prev = self.active_window_mode;
        log::info!(
            "window mode: {prev:?} -> {mode:?} (maximized={}, decorated={}, inner={}x{})",
            window.is_maximized(),
            window.is_decorated(),
            window.inner_size().width,
            window.inner_size().height,
        );

        // Snapshot current windowed geometry when leaving Windowed mode (skip overwriting
        // if a previous un-fullscreen restore is still settling so a transient bounce can't clobber it).
        if prev == WindowMode::Windowed && mode.is_fullscreen_like() {
            if self.pending_windowed_restore.as_ref().is_some_and(|p| Instant::now() >= p.until) {
                self.pending_windowed_restore = None;
            }
            if self.pending_windowed_restore.is_none() {
                self.maximized_before_full_screen = window.is_maximized();
                if !self.maximized_before_full_screen {
                    let inner = window.inner_size();
                    if inner.width >= 200 && inner.height >= 150 {
                        self.saved_windowed_size = Some(inner);
                    }
                    if let Ok(pos) = window.outer_position() {
                        self.saved_windowed_pos = Some(pos);
                    }
                }
            }
            self.resize_after_full_screen = false;
            self.pending_windowed_restore = None;
        }
        if mode.is_fullscreen_like() {
            self.last_fullscreen_mode = mode;
        }

        match mode {
            WindowMode::Windowed => {
                window.set_fullscreen(None);
                if !window.is_decorated() {
                    window.set_decorations(true);
                }
                if window.is_minimized() == Some(true) {
                    window.set_minimized(false);
                }
                if self.maximized_before_full_screen {
                    window.set_maximized(true);
                    self.pending_windowed_restore = None;
                } else {
                    if window.is_maximized() {
                        window.set_maximized(false);
                    }
                    let target = if !self.resize_after_full_screen {
                        self.saved_windowed_size
                            .map(winit::dpi::Size::Physical)
                            .unwrap_or_else(|| self.clamped_window_size(window))
                    } else {
                        self.clamped_window_size(window)
                    };
                    let restore_pos = self.saved_windowed_pos.or_else(|| {
                        window.current_monitor().or_else(|| window.primary_monitor()).map(|monitor| {
                            let mon_pos = monitor.position();
                            let mon_size = monitor.size();
                            let phys = target.to_physical::<u32>(window.scale_factor().max(1.0));
                            let x = mon_pos.x + (mon_size.width.saturating_sub(phys.width) / 2) as i32;
                            let y = mon_pos.y + (mon_size.height.saturating_sub(phys.height) / 2) as i32;
                            winit::dpi::PhysicalPosition::new(x, y)
                        })
                    });
                    self.pending_windowed_restore = Some(PendingWindowedRestore {
                        target,
                        pos: restore_pos,
                        until: Instant::now() + Duration::from_millis(600),
                        retries_left: 4,
                    });
                    let _ = window.request_inner_size(target);
                    if let Some(pos) = restore_pos {
                        window.set_outer_position(pos);
                    }
                }
                self.resize_after_full_screen = false;
                window.set_visible(true);
                window.focus_window();
                window.request_redraw();
            }
            WindowMode::Borderless => {
                self.pending_windowed_restore = None;
                #[cfg(target_os = "macos")]
                {
                    // True Windowed Borderless on the current macOS Space (instant Cmd+Tab).
                    window.set_fullscreen(None);
                    window.set_decorations(false);
                    if let Some(monitor) = window.current_monitor().or_else(|| window.primary_monitor()) {
                        window.set_outer_position(monitor.position());
                        let _ = window.request_inner_size(monitor.size());
                    }
                    window.set_visible(true);
                    window.focus_window();
                }
                #[cfg(target_os = "linux")]
                {
                    // Wayland/X11 fullscreen hides titlebars automatically; keep CSD intact
                    // so returning to Windowed never triggers a degenerate 2x1 sctk-adwaita rebuild.
                    let monitor = window.current_monitor().or_else(|| window.primary_monitor());
                    window.set_fullscreen(Some(Fullscreen::Borderless(monitor)));
                }
                #[cfg(not(any(target_os = "macos", target_os = "linux")))]
                {
                    // On Windows (winit 0.30), entering fullscreen while `WS_MAXIMIZE` is still
                    // set (and especially after `set_decorations(false)`) triggers winit's
                    // `WM_NCCALCSIZE` maximized clamp to `rcWork` (e.g. 1920x1040 instead of
                    // 1920x1080), leaving black bars where the hidden taskbar was plus 16:9
                    // pillarboxes. Clear maximize first (`maximized_before_full_screen` is
                    // already snapshotted above) and keep `MARKER_DECORATIONS` intact because
                    // `set_fullscreen` strips `WS_OVERLAPPEDWINDOW` on its own without the
                    // undecorated-shadow `WM_NCCALCSIZE` offset.
                    if window.is_maximized() {
                        window.set_maximized(false);
                    }
                    if !window.is_decorated() {
                        window.set_decorations(true);
                    }
                    let monitor = window.current_monitor().or_else(|| window.primary_monitor());
                    window.set_fullscreen(Some(Fullscreen::Borderless(monitor)));
                }
            }
            WindowMode::Fullscreen => {
                self.pending_windowed_restore = None;
                #[cfg(target_os = "macos")]
                {
                    window.set_decorations(true);
                    window.set_fullscreen(Some(Fullscreen::Borderless(None)));
                }
                #[cfg(target_os = "linux")]
                {
                    use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
                    let is_wayland = matches!(
                        window.display_handle().map(|d| d.as_raw()),
                        Ok(RawDisplayHandle::Wayland(_))
                    );
                    let monitor = window.current_monitor().or_else(|| window.primary_monitor());
                    if is_wayland {
                        // Wayland has no exclusive RandR mode switch (`Fullscreen::Exclusive` is a
                        // no-op in winit's Wayland backend); `xdg_toplevel::set_fullscreen`
                        // (`Fullscreen::Borderless`) is native Wayland fullscreen with direct scanout.
                        window.set_fullscreen(Some(Fullscreen::Borderless(monitor)));
                    } else if let Some(exclusive) = Self::best_exclusive_mode(window) {
                        window.set_fullscreen(Some(Fullscreen::Exclusive(exclusive)));
                        if window.fullscreen().is_none() {
                            window.set_fullscreen(Some(Fullscreen::Borderless(monitor)));
                        }
                    } else {
                        window.set_fullscreen(Some(Fullscreen::Borderless(monitor)));
                    }
                }
                #[cfg(not(any(target_os = "macos", target_os = "linux")))]
                {
                    // Clear maximize before entering exclusive fullscreen and keep winit's
                    // `MARKER_DECORATIONS` intact so `WM_NCCALCSIZE` never clamps the
                    // fullscreen client rect to the taskbar work area (`rcWork`).
                    if window.is_maximized() {
                        window.set_maximized(false);
                    }
                    if !window.is_decorated() {
                        window.set_decorations(true);
                    }
                    let monitor = window.current_monitor().or_else(|| window.primary_monitor());
                    if let Some(exclusive) = Self::best_exclusive_mode(window) {
                        window.set_fullscreen(Some(Fullscreen::Exclusive(exclusive)));
                        if window.fullscreen().is_none() {
                            window.set_fullscreen(Some(Fullscreen::Borderless(monitor)));
                        }
                    } else {
                        window.set_fullscreen(Some(Fullscreen::Borderless(monitor)));
                    }
                }
            }
        }
        self.active_window_mode = mode;
        }
    }

    fn toggle_fullscreen(&mut self) {
        let next = if self.active_window_mode.is_fullscreen_like() {
            WindowMode::Windowed
        } else {
            self.last_fullscreen_mode
        };
        self.apply_window_mode(next);
        self.settings.window_mode = next;
        self.settings.fullscreen = next.is_fullscreen_like();
        self.settings.save();
    }

    fn apply_volume(&self) {
        if let Some(audio) = &self.audio {
            audio.set_volume(if self.settings.mute { 0.0 } else { self.settings.volume });
        }
    }

    /// pushes dynamic PC quality & KIU GPU fast-path flags into `zakuro-gpu`.
    fn sync_gpu_flags(&self) {
        use std::sync::atomic::Ordering::Relaxed;
        let Some(game) = &self.game else { return };
        let flags = game.system.gpu.flags();
        flags.anisotropy.store(self.settings.anisotropy.clamp(1, 16) as u8, Relaxed);
        flags.skip_right_eye.store(self.settings.stereo == settings::Stereo3d::Off, Relaxed);
        let is_vulkan = self.backend.as_ref().is_some_and(Backend::is_vulkan);
        let sec_active = self.active_secondary_screen();
        zakuro_gpu::set_dual_screen_active(sec_active.is_some());
        flags.skip_screen_sync.store(
            game.is_kiu && is_vulkan && sec_active != Some(Screen::Top),
            Relaxed,
        );
        flags.self_chunks.store(if game.is_kiu { 8 } else { 1 }, Relaxed);
    }

    /// pushes the active KIU battle HUD profile (Air Combat vs. Ground Combat) & dialogue
    /// portrait customization into `zakuro-gpu`.
    fn sync_hud_config(&mut self) {
        let flying = self.game.as_ref().is_some_and(|g| g.flying);
        self.last_hud_flying = Some(flying);
        let mode = if flying {
            settings::HudCombatMode::Air
        } else {
            settings::HudCombatMode::Ground
        };
        let gpu_cfg = self.settings.hud.to_gpu_config(mode);
        zakuro_gpu::set_hud_config(gpu_cfg);
        zakuro_gpu::set_hud_scale(gpu_cfg.hud_scale);
        zakuro_gpu::set_hud_preview_capture_mask(if self.hud_preview.is_rom_extracted() {
            0
        } else {
            self.hud_preview.missing_mask()
        });
    }

    /// Ensures the deterministic official Kid Icarus: Uprising HUD preview sprites
    /// are extracted from the user's loaded ROM into `<data_dir>/cache/hud_preview/`
    /// on a lightweight background thread so startup never hitches.
    fn ensure_hud_preview_assets_for_rom(&mut self, rom_path: &Path) {
        let Some(data_dir) = self.data_dir.as_deref() else {
            return;
        };
        let cache_dir = hud_preview::cache_dir(data_dir);
        if hud_rom_assets::is_cache_populated(&cache_dir) {
            if !self.hud_preview.is_rom_extracted() {
                self.hud_preview.reload_from_cache_dir(&cache_dir);
                zakuro_gpu::set_hud_preview_capture_mask(0);
            }
            self.hud_preview_extracted_rom = Some(rom_path.to_path_buf());
            return;
        }
        if self.hud_preview_extract_rx.is_some()
            || self.hud_preview_extracted_rom.as_deref() == Some(rom_path)
        {
            return;
        }
        self.hud_preview_extracted_rom = Some(rom_path.to_path_buf());
        let rom = rom_path.to_path_buf();
        let (tx, rx) = std::sync::mpsc::channel();
        self.hud_preview_extract_rx = Some(rx);
        let spawn = std::thread::Builder::new()
            .name("kiu-hud-assets".into())
            .spawn(move || {
                match hud_rom_assets::ensure_official_hud_preview_assets(&rom, &cache_dir) {
                    Ok(count) if count > 0 => {
                        let _ = tx.send(cache_dir);
                    }
                    Ok(_) => {}
                    Err(err) => {
                        log::warn!("hud_rom_assets: extraction skipped ({err})");
                    }
                }
            });
        if let Err(err) = spawn {
            log::warn!("hud_rom_assets: failed to spawn extractor thread: {err}");
            self.hud_preview_extract_rx = None;
        }
    }

    /// Plays a ROM-extracted Kid Icarus: Uprising UI sound effect if Menu SFX is enabled
    /// and audio is not muted.
    fn play_ui_sfx(&self, kind: ui_sfx::UiSfxKind) {
        if !self.settings.menu_sfx || self.settings.mute {
            return;
        }
        let Some(audio) = &self.audio else {
            return;
        };
        if let Some(clip) = self.ui_sfx_bank.clip(kind) {
            audio.play_ui_sfx(clip, kind.default_gain());
        }
    }

    /// Extracts KIU's resident menu SFX waves (`CWAR[0]` in `resident/02.snd`) on a
    /// lightweight background thread whenever a KIU ROM boots.
    fn ensure_ui_sfx_for_rom(&mut self, rom_path: &Path) {
        if self.ui_sfx_extract_rx.is_some()
            || self.ui_sfx_loaded_rom.as_deref() == Some(rom_path)
        {
            return;
        }
        self.ui_sfx_loaded_rom = Some(rom_path.to_path_buf());
        let rom = rom_path.to_path_buf();
        let (tx, rx) = std::sync::mpsc::channel();
        self.ui_sfx_extract_rx = Some(rx);
        let spawn = std::thread::Builder::new()
            .name("kiu-ui-sfx".into())
            .spawn(move || match ui_sfx::UiSfxBank::load_from_rom(&rom) {
                Ok(bank) => {
                    let _ = tx.send(bank);
                }
                Err(err) => {
                    log::warn!("ui_sfx: ROM extraction skipped ({err})");
                }
            });
        if let Err(err) = spawn {
            log::warn!("ui_sfx: failed to spawn extractor thread: {err}");
            self.ui_sfx_extract_rx = None;
        }
    }

    /// Ensures the deterministic Pastel Duotone Wash achievement badges are
    /// extracted from the user's loaded ROM into `<data_dir>/cache/ach_icons/v3/`
    /// on a lightweight background thread so startup never hitches.
    #[cfg(not(target_os = "horizon"))]
    fn ensure_achievement_portraits_for_rom(&mut self, rom_path: &Path) {
        let Some(data_dir) = self.data_dir.as_deref() else {
            return;
        };
        let cache_dir = hud_rom_assets::ach_icons_cache_dir(data_dir);
        if hud_rom_assets::is_ach_portrait_cache_populated(&cache_dir) {
            self.menus.achievements.icons.set_cache_dir(Some(cache_dir));
            self.ach_portrait_extracted_rom = Some(rom_path.to_path_buf());
            return;
        }
        if self.ach_portrait_extract_rx.is_some()
            || self.ach_portrait_extracted_rom.as_deref() == Some(rom_path)
        {
            return;
        }
        self.ach_portrait_extracted_rom = Some(rom_path.to_path_buf());
        let rom = rom_path.to_path_buf();
        let (tx, rx) = std::sync::mpsc::channel();
        self.ach_portrait_extract_rx = Some(rx);
        let spawn = std::thread::Builder::new()
            .name("kiu-ach-stamps".into())
            .spawn(move || {
                match hud_rom_assets::ensure_achievement_portrait_stamps(&rom, &cache_dir) {
                    Ok(count) if count > 0 => {
                        let _ = tx.send(cache_dir);
                    }
                    Ok(_) => {}
                    Err(err) => {
                        log::warn!("hud_rom_assets: achievement portrait extraction skipped ({err})");
                    }
                }
            });
        if let Err(err) = spawn {
            log::warn!("hud_rom_assets: failed to spawn achievement stamp thread: {err}");
            self.ach_portrait_extract_rx = None;
        }
    }

    /// saves the settings and puts to use what can change right away.
    /// Starts a new copy of the app and closes this one, the game stopped (and saved) first.
    /// Returns false when the new copy could not be started.
    fn restart_app(&mut self, event_loop: &ActiveEventLoop) -> bool {
        self.flush_pending_zoom_save();
        self.stop_active_game();
        match updater::relaunch_updated_app(None) {
            Ok(()) => {
                self.stop = true;
                event_loop.exit();
                true
            }
            Err(err) => {
                log::warn!("could not restart: {err}");
                false
            }
        }
    }

    fn ensure_data_dir_initialized(&mut self) {
        self.defer_first_run_writes = false;
        if !self.log_file_opened {
            if let Some(dir) = &self.data_dir {
                report::to_file(dir);
                if !updater::is_managed_by_recomplauncher() {
                    bring_saves(dir);
                }
                self.log_file_opened = true;
            }
        }
    }

    fn apply_storage_paths(&mut self, paths: storage::StoragePaths, open_log: bool) {
        let old_data_dir = self.data_dir.clone();
        self.storage = paths;
        self.data_dir = self.storage.data_dir.clone();
        storage::set_active_mode(self.storage.mode);
        settings::set_settings_path(self.storage.settings_path.clone());
        if self.storage.mode.is_self_contained() {
            zakuro_gpu::set_pipeline_cache_dir(
                self.data_dir.as_ref().map(|d| d.join("cache").join("pipelines")),
            );
        } else {
            zakuro_gpu::set_pipeline_cache_dir(None);
        }
        self.library = Library::new(self.data_dir.clone());
        self.menus.storage.sync_from_paths(&self.storage);
        self.refresh_mods_ui();
        #[cfg(not(target_os = "horizon"))]
        if let Some(new_dir) = self.data_dir.as_deref() {
            self.menus.achievements.store.reload_from_data_dir(new_dir);
            self.menus
                .achievements
                .icons
                .set_cache_dir(Some(hud_rom_assets::ach_icons_cache_dir(new_dir)));
            self.ach_portrait_extracted_rom = None;
        }

        if let Some(new_dir) = &self.data_dir {
            if open_log {
                self.defer_first_run_writes = false;
                report::to_file(new_dir);
                self.log_file_opened = true;
            }
            if let Some(game) = &mut self.game {
                game.system.config.data_dir = Some(new_dir.clone());
                game.system.services.fs.user_dir = new_dir.join("user");
                if let Some(old_dir) = &old_data_dir {
                    if let Ok(rel) = game.path.strip_prefix(old_dir) {
                        let remapped = new_dir.join(rel);
                        if remapped.is_file() {
                            game.path = remapped;
                        }
                    }
                }
            }
        }

        if self.storage.mode == storage::StorageMode::Portable {
            self.start_leftover_standard_scan();
        } else {
            self.menus.storage.leftover_standard_size = None;
            self.menus.storage.scanning_leftover = false;
            self.menus.storage.confirm_leftover_cleanup = false;
            self.storage_leftover_rx = None;
        }
    }

    fn start_old_folder_size_scan(&mut self) {
        let data_dir = self.storage.data_dir.clone();
        let config_dir = if self.storage.mode == storage::StorageMode::Standard {
            self.storage.standard_config_dir.clone()
        } else {
            None
        };
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("zakuro-storage-size".into())
            .spawn(move || {
                let (exists, size) = storage::combined_storage_size(
                    data_dir.as_deref(),
                    config_dir.as_deref(),
                );
                let _ = tx.send(exists.then_some(size));
            })
            .expect("spawn storage size scan thread");
        self.menus.storage.scanning_old_size = true;
        self.menus.storage.old_folder_size = None;
        self.storage_size_rx = Some(rx);
    }

    fn start_leftover_standard_scan(&mut self) {
        if self.storage.mode != storage::StorageMode::Portable {
            return;
        }
        let std_data = self.storage.standard_data_dir.clone();
        let std_cfg = self.storage.standard_config_dir.clone();
        let active_dir = self.storage.data_dir.clone();
        // Never treat the active portable folder itself as a leftover standard folder.
        if let (Some(sd), Some(ad)) = (&std_data, &active_dir) {
            if storage::same_path(sd, ad) {
                self.menus.storage.leftover_standard_size = None;
                return;
            }
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("zakuro-leftover-scan".into())
            .spawn(move || {
                let (exists, size) = storage::combined_storage_size(
                    std_data.as_deref(),
                    std_cfg.as_deref(),
                );
                let _ = tx.send(exists.then_some(size));
            })
            .expect("spawn leftover scan thread");
        self.menus.storage.scanning_leftover = true;
        self.storage_leftover_rx = Some(rx);
    }

    fn poll_storage_jobs(&mut self) {
        if let Some(rx) = &self.storage_size_rx {
            match rx.try_recv() {
                Ok(size) => {
                    self.menus.storage.old_folder_size = size;
                    self.menus.storage.scanning_old_size = false;
                    self.storage_size_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.menus.storage.scanning_old_size = false;
                    self.storage_size_rx = None;
                }
            }
        }

        if let Some(rx) = &self.storage_leftover_rx {
            match rx.try_recv() {
                Ok(size) => {
                    self.menus.storage.leftover_standard_size = size;
                    self.menus.storage.scanning_leftover = false;
                    self.storage_leftover_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.menus.storage.scanning_leftover = false;
                    self.storage_leftover_rx = None;
                }
            }
        }

        if let Some(rx) = &self.storage_leftover_cleanup_rx {
            match rx.try_recv() {
                Ok(res) => {
                    self.menus.storage.cleaning_leftover = false;
                    self.storage_leftover_cleanup_rx = None;
                    match res {
                        Ok(report) => {
                            let msg = if report.skipped_files.is_empty() {
                                if report.bytes_freed > 0 {
                                    format!(
                                        "Removed leftover AppData / System folder (freed {}).",
                                        storage::format_bytes(report.bytes_freed)
                                    )
                                } else {
                                    "Removed leftover AppData / System folder.".to_owned()
                                }
                            } else {
                                format!(
                                    "Cleaned up leftover AppData / System folder ({} in-use file(s) skipped: {}).",
                                    report.skipped_files.len(),
                                    report.skipped_files.join(", ")
                                )
                            };
                            self.menus.storage.notice = Some((false, msg));
                            self.start_leftover_standard_scan();
                        }
                        Err(err) => {
                            self.menus.storage.notice = Some((true, err));
                        }
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.menus.storage.cleaning_leftover = false;
                    self.storage_leftover_cleanup_rx = None;
                }
            }
        }

        if let Some(job) = &self.storage_migration {
            if let Some(result) = job.try_finish() {
                self.storage_migration = None;
                self.menus.storage.migration_progress = None;
                match result {
                    Ok(done) => {
                        log::info!(
                            "storage migration finished: mode={:?}, copied={} B, freed={} B, skipped={}, backup={:?}",
                            done.new_paths.mode,
                            done.bytes_copied,
                            done.cleanup.bytes_freed,
                            done.cleanup.skipped_files.len(),
                            done.preserved_backup_dir,
                        );
                        self.settings = done.updated_settings;
                        self.menus.storage.switch_panel_open = false;
                        self.menus.storage.old_folder_size = None;
                        self.apply_storage_paths(done.new_paths, true);
                        self.menus.storage.notice = Some((false, done.summary_message));
                    }
                    Err(err) => {
                        log::warn!("storage migration failed: {err}");
                        self.menus.storage.notice = Some((true, err));
                    }
                }
            } else {
                self.menus.storage.migration_progress = Some(job.snapshot());
            }
        }
    }

    fn apply_settings(&mut self) {
        self.ensure_data_dir_initialized();
        self.zoom_save_deadline = None;
        if self.settings.renderer_trial.is_none() {
            self.menus.backend_trial = None;
        }
        self.settings.save();
        // the shared font's stand-in is made once, a change here shows from
        // the next start, or from this one before a game has asked for it.
        zakuro_core::services::shared_font::set_font_override(self.settings.font_path.clone());
        let wanted_res = self.settings.resolution.clamp(1, zakuro_gpu::MAX_SCALE);
        let cli_res_pinned = self.options.resolution.is_some();
        let slider = self.settings.slider_3d();
        kiu_common::set_native_60fps_wanted(
            self.settings.native_60fps
                && self.settings.fps_limit != FpsLimit::Fps30
                && !kiu_common::together_active(),
        );
        let native_60_active = self.game.as_ref().is_some_and(|g| g.is_kiu) && kiu_common::native_60fps_active();
        let interp = wants_gpu_interpolation(
            self.settings.frame_interpolation,
            self.settings.fps_limit,
            native_60_active,
        );
        if let Some(game) = &mut self.game {
            if let Some(ptr) = game.kiu_sound_engine_ptr {
                sync_kiu_voice_volume(
                    &mut game.system.memory,
                    ptr,
                    self.settings.voice_volume,
                    &mut game.kiu_voice_vol_active,
                );
            }
            if !cli_res_pinned && game.system.gpu.scale() != wanted_res {
                let actual = game.system.set_resolution(wanted_res);
                self.interp_load_guard.reset();
                log::info!("internal resolution -> {actual}x");
            }
            if !interp {
                self.interp_load_guard.reset();
            }
            let mp_throttled = self.room.is_some() && self.interp_load_guard.is_throttled(Instant::now());
            let effective_interp = interp && !mp_throttled;
            let effective_replay = effective_interp && self.settings.fps_limit.is_high_fps();
            if !game.is_kiu {
                if game.system.gpu.interpolating() != effective_interp {
                    let on = game.system.set_interpolation(effective_interp);
                    log::info!("frame interpolation {}", if on { "on" } else { "off" });
                }
                game.system.set_interpolation_replay(effective_replay);
            } else if !effective_interp && game.system.gpu.interpolating() {
                game.system.set_interpolation(false);
            } else if game.system.gpu.interpolating() {
                game.system.set_interpolation_replay(effective_replay);
            }
            // games read the 3D slider every frame
            if game.system.config.slider_3d != slider {
                game.system.set_slider_3d(slider);
            }
            if game.system.config.texture_packs != self.settings.texture_packs {
                let count = game.system.reload_texture_packs(self.settings.texture_packs);
                self.menus.mods.active_texture_count = count;
                log::info!(
                    "texture packs {} ({count} textures)",
                    if self.settings.texture_packs { "on" } else { "off" }
                );
            }
            if game.system.config.online_mode != self.settings.online_mode {
                game.system.config.online_mode = self.settings.online_mode;
                if !self.settings.online_mode.is_online() {
                    zakuro_core::services::ac::disconnect(&mut game.system);
                }
            }
        }
        self.next_present = Instant::now();
        self.last_replay_rendered = None;
        self.sync_gpu_flags();
        self.settings.hud_scale = self.settings.hud.hud_scale;
        self.sync_hud_config();
        self.apply_camera();
        self.bindings_flying = self.game.as_ref().is_some_and(|g| g.flying);
        self.live_keys = self.settings.live_keys(self.bindings_flying);
        self.live_pad = self.settings.live_pad(self.bindings_flying);
        self.keyboard.set_keys(self.live_keys.clone());
        self.keyboard.set_sprint_mode(self.settings.sprint_mode);
        self.keyboard.set_air_manual_barrel_roll(self.settings.air_manual_barrel_roll);
        self.keyboard.set_walk_by_default(self.settings.walk_by_default);
        self.sprint.reset();
        self.gamepads.set_buttons(self.live_pad.clone());
        self.gamepads.set_deadzone(self.settings.pad_deadzone);
        self.gamepads.set_use_sdl_controller(self.settings.use_sdl_controller);
        self.gamepads.set_gyro_enabled(self.settings.pad_gyro);
        self.gamepads.set_gyro_space(self.settings.pad_gyro_space);
        self.gamepads.set_dsu_config(gyro::DsuConfig {
            enabled: self.settings.dsu_gyro,
            host: self.settings.dsu_host.clone(),
            port: self.settings.dsu_port,
            prefer: self.settings.dsu_prefer,
        });
        self.link_room();
        zakuro_gpu::set_reticle_scale(self.settings.reticle_scale);
        kiu_common::set_reticle_scale(self.settings.reticle_scale);
        kiu_common::set_expand_land_pitch(self.settings.expand_land_pitch);
        kiu_common::set_reposition_dash_lock_on_only(self.settings.reposition_dash_lock_on_only);
        kiu_common::set_land_camera_distance(self.settings.land_camera_distance);
        kiu_common::set_land_fov_offset(self.settings.land_fov_offset);
        kiu_common::set_air_fov_offset(self.settings.air_fov_offset);
        zakuro_gpu::set_post_fx_config(self.settings.post_fx);
        self.apply_volume();
        self.apply_layout();
        self.sync_button_prompts();
    }

    /// Synchronizes live dynamic button prompts (3DS `SharedFont` PUA glyphs +
    /// Dolphin-style `dynamic_input_textures/`) with the active input device and
    /// live bindings. Zero steady-state cost when unchanged.
    fn sync_button_prompts(&mut self) {
        let Some(game) = &mut self.game else {
            return;
        };
        let detected = self.gamepads.snapshot().detected_style;
        let device = prompts::resolve_prompt_device(
            self.settings.button_prompts,
            self.last_prompt_gamepad,
            self.settings.pad_labels,
            detected,
        );
        let glyph_set = prompts::build_prompt_glyph_set(device, &self.live_keys, &self.live_pad);
        if self.last_applied_prompts.as_ref() == Some(&glyph_set) {
            return;
        }
        let dyn_state = prompts::build_dynamic_input_state(device, &self.live_keys, &self.live_pad);
        game.system.set_button_prompts(glyph_set.clone(), dyn_state);
        self.last_applied_prompts = Some(glyph_set);
    }

    /// Saves pending scroll-wheel camera zoom adjustments once debouncing settles or on exit.
    fn flush_pending_zoom_save(&mut self) {
        if self.zoom_save_deadline.take().is_some() {
            self.ensure_data_dir_initialized();
            self.settings.save();
        }
    }

    /// gives the running game's cameras what the settings say they see,
    /// when it is not what they have.
    fn apply_camera(&mut self) {
        let wanted = (self.settings.camera, self.settings.camera_picture.clone());
        let Some(game) = &mut self.game else { return };
        if self.camera.as_ref() == Some(&wanted) {
            return;
        }
        game.system.camera = match &wanted {
            (CameraSource::Webcam, _) => Some(Box::new(camera::Webcam::default())),
            (CameraSource::Picture, Some(path)) => match camera::picture(path) {
                Ok(picture) => {
                    log::info!("the cameras see {}", path.display());
                    Some(Box::new(picture))
                }
                Err(error) => {
                    self.menus.message = Some(error);
                    None
                }
            },
            _ => None,
        };
        self.camera = Some(wanted);
    }

    /// Returns which 3DS screen is currently routed to a secondary physical Android
    /// display (AYN Thor, Ayaneo Pocket DS, Retroid Dual Screen, LG Dual Screen, USB-C/HDMI).
    fn active_secondary_screen(&self) -> Option<Screen> {
        if !cfg!(target_os = "android") || android_bridge::secondary_display_info().is_none() {
            return None;
        }
        match self.settings.android_secondary_display {
            settings::SecondaryDisplayMode::Off => None,
            settings::SecondaryDisplayMode::BottomScreen => Some(Screen::Bottom),
            settings::SecondaryDisplayMode::TopScreen => Some(Screen::Top),
        }
    }

    /// puts the screens' arrangement and the window scale to use, sizing
    /// the window to them.
    /// the screens shown now, the automatic layout's by whether the game is
    /// in play; before a game runs, as in menus.
    fn screens(&self) -> zakuro_gpu::ScreenLayout {
        if let Some(sec) = self.active_secondary_screen() {
            return match sec {
                Screen::Bottom => zakuro_gpu::ScreenLayout::TopOnly,
                Screen::Top => zakuro_gpu::ScreenLayout::BottomOnly,
            };
        }
        if let Some(game) = &self.game {
            if game.is_kiu && self.layout == Screens::Auto {
                return game.kiu.layout;
            }
            return self.layout.screens_in(game.out_of_play <= IN_PLAY_QUIET);
        }
        self.layout.screens_in(false)
    }

    /// Preferred top-screen logical width (at 240p height), resolving `MatchDisplay`
    /// against the active eye viewport's physical aspect ratio.
    fn preferred_top_width(&self) -> f32 {
        match &self.window {
            Some(window) => {
                let s = window.inner_size();
                let eye_w = if self.settings.stereo == settings::Stereo3d::SideBySide {
                    (s.width / 2).max(1)
                } else {
                    s.width
                };
                self.settings.top_shape.width_for_viewport(eye_w, s.height)
            }
            None => self.settings.top_shape.width(),
        }
    }

    /// Effective top-screen logical width (at 240p height), expanding battles
    /// to 16:9 / 21:9 while keeping scripted / merged menus and the title screen
    /// cleanly proportioned at <= 16:9.
    fn effective_top_width(&self) -> f32 {
        let screens = self.screens();
        let on_title = self.game.as_ref().is_some_and(|g| g.is_kiu && g.kiu.on_title);
        kiu_common::effective_top_width(self.preferred_top_width(), screens, on_title)
    }

    fn apply_layout(&mut self) {
        if cfg!(target_os = "android") {
            let orient_code = self.settings.android_orientation.resolve_jni_code(self.settings.layout);
            if orient_code != self.android_orientation_code {
                self.android_orientation_code = orient_code;
                android_bridge::set_orientation_mode(orient_code);
            }
            let sec_code = self.settings.android_secondary_display.jni_code();
            if sec_code != self.android_secondary_mode_code {
                self.android_secondary_mode_code = sec_code;
                android_bridge::set_secondary_display_mode(sec_code);
            }
        }
        let sec_active = self.active_secondary_screen();
        let sec_changed = sec_active != self.android_secondary_active;
        if sec_changed {
            self.android_secondary_active = sec_active;
            if let Some(game) = &mut self.game {
                game.last_secondary_frame = u64::MAX;
            }
        }
        zakuro_gpu::set_dual_screen_active(sec_active.is_some());
        if sec_changed {
            self.sync_gpu_flags();
        }
        let eff_width = self.effective_top_width();
        let eff_aspect = eff_width / 240.0;
        let cur_screens = sec_changed.then(|| self.screens());
        zakuro_gpu::set_top_aspect(eff_aspect);
        kiu_common::set_target_aspect(eff_aspect);
        if let Some(backend) = &mut self.backend {
            backend.set_top_width(eff_width);
            backend.set_scaling(self.settings.filter.screens(), self.settings.integer_scale);
            backend.set_stereo(self.settings.stereo());
            backend.set_vsync(self.settings.vsync);
            if let Some(screens) = cur_screens {
                backend.set_layout(screens);
            }
        }
        if let Some(gui) = &mut self.gui {
            gui.set_stereo(self.settings.stereo());
        }
        if self.active_window_mode != self.settings.window_mode {
            self.apply_window_mode(self.settings.window_mode);
        }
        let scale = if self.options.scale.is_none() { self.settings.scale.max(1) } else { self.scale };
        if scale != self.scale || self.settings.layout != self.layout || self.settings.top_shape != self.top_shape {
            self.scale = scale;
            self.layout = self.settings.layout;
            self.top_shape = self.settings.top_shape;
            if let Some(game) = &self.game {
                if game.is_kiu {
                    let bypass_merged = self.layout != Screens::Auto
                        || sec_active.is_some()
                        || game.kiu.bottom.menu_override;
                    game.system
                        .gpu
                        .flags()
                        .menu_override
                        .store(bypass_merged, std::sync::atomic::Ordering::Relaxed);
                }
            }
            let screens = self.screens();
            if let Some(backend) = &mut self.backend {
                backend.set_layout(screens);
            }
            // a full screen or maximized window keeps its size, resizing
            // it would take it out of that, full screen fits it on leaving
            if self.active_window_mode.is_fullscreen_like() {
                self.resize_after_full_screen = true;
            } else if let Some(window) = &self.window {
                if !window.is_maximized() {
                    let _ = window.request_inner_size(self.clamped_window_size(window));
                }
            }
        }
    }

    /// the window size that fits the screens at the chosen scale.
    fn window_size(&self) -> winit::dpi::Size {
        let kiu_16x9 = self.layout == Screens::Auto
            && (self.kiu_mode
                || self.linked.is_some()
                || self.game.as_ref().is_some_and(|game| game.is_kiu));
        let (width, height) = if kiu_16x9 {
            let h = 240 * self.scale;
            let logical_w = self.top_shape.width().max(zakuro_gpu::backend::FUSE_DECK_WIDTH);
            let w = (logical_w * self.scale as f32).round() as u32;
            if let (true, Some(window)) = (self.settings.integer_scale, &self.window) {
                let times = (self.scale as f64 * window.scale_factor()).round().max(1.0) as u32;
                let pw = (logical_w * times as f32).round() as u32;
                return winit::dpi::PhysicalSize::new(pw, 240 * times).into();
            }
            return winit::dpi::LogicalSize::new(w, h).into();
        } else {
            self.layout.screens().size(self.top_shape.width())
        };
        // scaled by whole numbers, a desktop scaled by 125% say would leave a
        // border, so the window gets whole multiples of the screens' pixels
        if let (true, Some(window)) = (self.settings.integer_scale, &self.window) {
            let times = (self.scale as f64 * window.scale_factor()).round().max(1.0) as u32;
            return winit::dpi::PhysicalSize::new(width * times, height * times).into();
        }
        winit::dpi::LogicalSize::new(width * self.scale, height * self.scale).into()
    }

    /// recompiles the library's game at index, with the computer's C
    /// compiler, or the Zig Zakuro downloaded, or else, when download is
    /// set, with Zig downloaded first. with none of those it asks whether
    /// to download it.
    fn recompile(&mut self, index: usize, download: bool) {
        let Some(game) = self.library.games.get(index) else { return };
        self.jobs.retain(|job| job.program_id != game.program_id || !job.stage().finished());
        if self.jobs.iter().any(|job| job.program_id == game.program_id) {
            return;
        }
        let tools = zig::tools_dir(self.data_dir.as_deref());
        let toolchain = match recomp3ds::compile::check(None) {
            Ok(compiler) => Toolchain::Ready(compiler),
            Err(error) => match tools.as_deref().and_then(zig::installed) {
                Some(compiler) => Toolchain::Ready(compiler),
                None => match tools {
                    Some(tools) if download && zig::download_size().is_some() && zig::can_download() => Toolchain::Download(tools),
                    Some(_) if zig::download_size().is_some() && zig::can_download() => {
                        self.menus.compiler_offer = Some(index);
                        return;
                    }
                    Some(_) if zig::download_size().is_some() => {
                        self.menus.message =
                            Some(format!("Recompiling needs a C compiler, gcc or clang, or curl or wget for Zakuro to download one: {error}."));
                        return;
                    }
                    _ => {
                        self.menus.message = Some(format!("Recompiling needs a C compiler: {error}."));
                        return;
                    }
                },
            },
        };
        let update = game.update.as_ref().map(|update| update.path.as_path());
        self.jobs.push(Job::start(&game.path, update, game.program_id, &game.name, self.data_dir.as_deref(), toolchain));
    }

    /// tells about recompiles as they finish.
    fn poll_jobs(&mut self) {
        let mut finished = Vec::new();
        for job in &mut self.jobs {
            if !job.announced && job.stage().finished() {
                job.announced = true;
                finished.push((job.program_id, job.name.clone(), job.stage()));
            }
        }
        for (program_id, name, stage) in finished {
            match stage {
                Stage::Done => {
                    self.library.refresh_recompiled();
                    let playing = self.game.as_ref().is_some_and(|game| game.system.title.as_ref().is_some_and(|title| title.program_id() == program_id));
                    let installed = zakuro_core::recompiled::installed(program_id);
                    if let (true, Some(game), Some(path)) = (playing, self.game.as_mut(), installed) {
                        // from here on the game runs on the new code, no reset needed
                        match zakuro_core::loader::swap_recompiled(&mut game.system, &path) {
                            Ok(()) => self.menus.message = Some(format!("{name} is recompiled, and it runs on the new code now.")),
                            Err(error) => {
                                log::warn!("could not switch {name} to its new code, {error}");
                                self.menus.message = Some(format!("{name} is recompiled. Reset it from the menu, Esc, to run it on the new code."));
                            }
                        }
                    }
                }
                Stage::Failed(error) if error != "cancelled" => {
                    self.menus.message = Some(format!("Recompiling {name} failed, {error}"));
                }
                _ => {}
            }
        }
    }

    fn trigger_practice_tab(&mut self, bx: u16, by: u16) {
        let in_kiu_pause = self.game.as_ref().is_some_and(|g| {
            g.is_kiu && g.kiu.layout == zakuro_gpu::ScreenLayout::Pause
        });
        self.menus.menu_open = false;
        self.menus.settings_open = false;
        self.menus.options_open = false;
        self.keyboard.release();
        self.set_mouse_aim(None);
        // If KIU's own Pause (`P` / `START`) screen is open over Practice Range,
        // pulse START for 2 frames and wait for Practice Range (`sub 7`) to resume
        // before tapping the bottom-screen PLAYERS/OPTIONS tab. Hold for 3 frames
        // so KIU's 5-tick release-window timer (`0x9e42d0`) always fires on release.
        let unpause_delay = if in_kiu_pause { 30 } else { 0 };
        self.practice_touch_pulse = Some((bx, by, unpause_delay, 3));
    }

    fn act(&mut self, action: Action, event_loop: &ActiveEventLoop) {
        match action {
            Action::Play(path) => {
                if let Err(error) = self.play(&path) {
                    self.menus.message = Some(error);
                }
            }
            Action::Recompile(index) => self.recompile(index, false),
            Action::DownloadCompiler(index) => self.recompile(index, true),
            Action::Mods(program_id) => {
                if let Some(data_dir) = &self.data_dir {
                    let folder = zakuro_core::mods::dir(data_dir, program_id);
                    let made = std::fs::create_dir_all(folder.join("romfs")).and_then(|()| std::fs::create_dir_all(folder.join("textures")));
                    match made {
                        Ok(()) => show_folder(&folder),
                        Err(error) => self.menus.message = Some(format!("The mods folder can't be made: {error}")),
                    }
                }
            }
            Action::CancelRecompile(program_id) => {
                for job in self.jobs.iter().filter(|job| job.program_id == program_id) {
                    job.cancel();
                }
            }
            Action::ChooseFolder => {
                self.open_picker(PendingDialogKind::ChooseFolder);
            }
            Action::SaveState => self.save_state(),
            Action::LoadState => self.load_state(),
            Action::HostLanRoom => self.host_room(),
            Action::JoinDirectRoom(address) => self.join_room(&address),
            Action::RefreshWsPublicRooms => self.refresh_ws_public_rooms(),
            Action::HostWsPublicRoom {
                name,
                description,
                region,
                max_players,
                password,
            } => self.host_ws_public_room(&name, &description, region, max_players, &password),
            Action::JoinWsPublicRoom { room_id, password } => {
                self.join_ws_public_room(&room_id, &password);
            }
            Action::RefreshPublicRooms => self.refresh_public_rooms(),
            Action::JoinCitraRoom { address, password } => self.join_citra_room(&address, &password),
            Action::SendRoomChat(message) => {
                if let Some(room) = &self.room {
                    room.send_chat(&message);
                }
            }
            Action::HostP2pRoom => self.host_p2p_room(),
            Action::JoinP2pRoom { invite_code, password } => {
                self.join_p2p_room(&invite_code, &password);
            }
            Action::CopyInviteCode(code) => {
                if let Some(gui) = &self.gui {
                    gui.ctx.copy_text(code.clone());
                }
                let _ = android_bridge::copy_to_clipboard(&code);
                self.menus.mp_ui.copied_until = Some(Instant::now() + Duration::from_secs(2));
                self.menus.toast = Some(("Invite code copied to clipboard.".into(), Instant::now()));
            }
            Action::LeaveRoom => self.leave_room(),
            Action::KickRoomMember { mac, ban } => {
                if let Some(room) = &self.room {
                    if room.kick_member(mac, ban) {
                        let msg = if ban {
                            "Player banned from this room."
                        } else {
                            "Player kicked from this room."
                        };
                        self.menus.toast = Some((msg.into(), Instant::now()));
                    }
                }
            }
            Action::DlpJoin(index) => self.join_download_play(index),
            Action::DlpLeave => {
                if let Some(guest) = &mut self.dlp_guest {
                    guest.leave();
                }
                self.dlp_own = None;
            }
            Action::ChooseCameraPicture => {
                self.open_picker(PendingDialogKind::ChooseCameraPicture);
            }
            Action::ChooseBackground => {
                self.open_picker(PendingDialogKind::ChooseBackground);
            }
            Action::ChooseFont => {
                self.open_picker(PendingDialogKind::ChooseFont);
            }
            Action::Rescan => {
                if let Some(folder) = self.settings.games.clone() {
                    self.library.scan(&folder);
                }
            }
            Action::Resume => {
                self.menus.menu_open = false;
                #[cfg(not(target_os = "horizon"))]
                {
                    self.menus.achievements_open = false;
                }
                self.keyboard.release();
                if !self.last_prompt_gamepad {
                    self.maybe_engage_battle_mouse_aim();
                }
            }
            Action::TogetherPracticePlayers => {
                self.trigger_practice_tab(82, 14);
            }
            Action::Reset => {
                if let Some(path) = self.game.as_ref().map(|game| game.path.clone()) {
                    self.menus.mods.worker.romfs_restart_needed = false;
                    if self.kiu_mode {
                        self.stop_active_game();
                        self.menus.settings_open = false;
                        self.launch_kiu_path(path, false, false);
                    } else if let Err(error) = self.play(&path) {
                        self.menus.message = Some(error);
                    }
                }
            }
            Action::Library => self.back_to_library(),
            Action::Fullscreen => self.toggle_fullscreen(),
            Action::SelectKiuRom => {
                self.open_picker(PendingDialogKind::SelectKiuRom);
            }
            Action::ChangeRom => {
                self.open_picker(PendingDialogKind::ChangeRom);
            }
            Action::RebuildAotCache => {
                let rom_path = self
                    .game
                    .as_ref()
                    .map(|game| game.path.clone())
                    .or_else(|| self.settings.rom_path.clone());
                self.stop_active_game();
                if let Some(path) = rom_path {
                    self.launch_kiu_path(path, true, false);
                } else {
                    self.kiu_launcher = KiuLauncher::NeedsRom {
                        notice: Some(kiu_common::RomNotice::missing_rom(KIU_ROM_HINT)),
                        hovered_file: false,
                    };
                }
            }
            Action::ImportSaveFiles => {
                self.open_picker(PendingDialogKind::ImportSaveFiles);
            }
            Action::ImportSaveFolder => {
                self.open_picker(PendingDialogKind::ImportSaveFolder);
            }
            Action::ExportSave => {
                if self.data_dir.is_none() {
                    self.menus.save_notice = Some((true, "No data directory configured.".to_owned()));
                    return;
                }
                self.open_picker(PendingDialogKind::ExportSave);
            }
            Action::ExportSettingsPreset(scope) => {
                self.menus.preset_notice = None;
                self.open_picker(PendingDialogKind::ExportSettingsPreset(scope));
            }
            Action::ImportSettingsPreset => {
                self.menus.preset_notice = None;
                self.open_picker(PendingDialogKind::ImportSettingsPreset);
            }
            Action::OpenSaveFolder => {
                if let Some(data_dir) = &self.data_dir {
                    let dir = saves::live_save_dir_for(data_dir, self.active_mod_program_id());
                    let _ = std::fs::create_dir_all(&dir);
                    show_folder(&dir);
                }
            }
            Action::TogglePortableFirstRun(enable) => {
                match storage::toggle_portable_first_run(&self.storage, enable) {
                    Ok(new_paths) => {
                        self.menus.storage.first_run_error = None;
                        self.menus.storage.notice = None;
                        self.apply_storage_paths(new_paths, false);
                        // If the newly selected folder already contains a saved settings.toml
                        // (e.g. an existing portable/ folder), reload those settings immediately.
                        if settings::exists() {
                            self.settings = Settings::load();
                            if self.kiu_mode {
                                self.settings.language = self.settings.language.clamp_for_kiu_eur();
                            }
                        }
                    }
                    Err(err) => {
                        log::warn!("portable toggle failed: {err}");
                        self.menus.storage.first_run_error = Some(err);
                    }
                }
            }
            Action::OpenDataFolder => {
                if let Some(dir) = &self.data_dir {
                    let _ = std::fs::create_dir_all(dir);
                    show_folder(dir);
                }
            }
            Action::PrepareStorageSwitch => {
                self.start_old_folder_size_scan();
            }
            Action::ConfirmStorageSwitch { copy_existing, cleanup_old } => {
                if self.storage_migration.is_some() {
                    return;
                }
                let Some((target_mode, _, _)) = self.storage.switch_destination() else {
                    self.menus.storage.notice = Some((true, "Storage mode cannot be switched here.".to_owned()));
                    return;
                };
                self.menus.storage.notice = None;
                self.menus.storage.confirm_leftover_cleanup = false;
                let job = storage::StorageMigrationJob::start(storage::MigrationRequest {
                    current_paths: self.storage.clone(),
                    target_mode,
                    copy_data: copy_existing,
                    cleanup_old,
                    current_settings: self.settings.clone(),
                });
                self.menus.storage.migration_progress = Some(job.snapshot());
                self.storage_migration = Some(job);
            }
            Action::CleanupLeftoverStandard => {
                if self.storage_leftover_cleanup_rx.is_some() || self.storage_migration.is_some() {
                    return;
                }
                let paths = self.storage.clone();
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::Builder::new()
                    .name("zakuro-storage-cleanup".into())
                    .spawn(move || {
                        let _ = tx.send(storage::cleanup_leftover_standard(&paths));
                    })
                    .expect("spawn leftover cleanup thread");
                self.menus.storage.cleaning_leftover = true;
                self.menus.storage.notice = None;
                self.storage_leftover_cleanup_rx = Some(rx);
            }
            Action::CheckForUpdates => {
                self.updater.start_check(self.settings.update_prereleases, self.data_dir.as_deref());
                self.menus.update_state = self.updater.state().clone();
            }
            Action::InstallUpdate => {
                self.updater.start_install(self.data_dir.as_deref());
                self.menus.update_state = self.updater.state().clone();
            }
            Action::KeepBackend => {
                self.menus.backend_trial = None;
                self.settings.confirm_renderer();
                self.settings.save();
            }
            Action::RevertBackend => {
                self.menus.backend_trial = None;
                let trying = self.settings.renderer;
                self.settings.revert_renderer();
                self.settings.save();
                if !self.restart_app(event_loop) {
                    self.menus.message = Some(format!(
                        "Went back to {} from {}. Close and reopen the app to use it.",
                        self.settings.renderer.name(),
                        trying.name()
                    ));
                }
            }
            Action::RestartForBackend => {
                self.settings.save();
                if !self.restart_app(event_loop) {
                    self.menus.message =
                        Some("Could not restart by itself. Close and reopen the app to use the new backend.".into());
                }
            }
            Action::RestartForWindowSystem => {
                self.settings.save();
                if !self.restart_app(event_loop) {
                    self.menus.message =
                        Some("Could not restart by itself. Close and reopen the app to use the new window system.".into());
                }
            }
            Action::RestartToUpdate => {
                self.flush_pending_zoom_save();
                let target = match self.updater.state() {
                    updater::UpdateState::ReadyToRestart { relaunch_target, .. } => relaunch_target.clone(),
                    _ => None,
                };
                self.stop_active_game();
                match updater::relaunch_updated_app(target.as_deref()) {
                    Ok(()) => {
                        self.stop = true;
                        event_loop.exit();
                    }
                    Err(err) => {
                        log::warn!("updater: relaunch failed: {err}");
                        self.menus.message = Some(format!(
                            "Update is installed, but automatic relaunch failed: {err}\n\nClose and reopen the app to use the new version."
                        ));
                    }
                }
            }
            Action::CalibrateGyro => {
                self.gamepads.recalibrate_gyro();
                self.menus.toast = Some(("Gyro calibrated — hold controller steady for a moment.".into(), Instant::now()));
            }
            Action::CopyReport => {
                if let (Some(game), Some(gui)) = (&self.game, &self.gui) {
                    let compat = self.menus.vulkan_compat.as_ref().map(|c| c.summary());
                    let mut text = report::diagnostic_summary(
                        Some((&game.name, &game.system)),
                        compat.as_deref(),
                        &self.menus.gpu_name,
                    );
                    if let Some(line) = self.menus.rom_check.report_line() {
                        text = format!("{line}\n{text}");
                    }
                    gui.ctx.copy_text(text.clone());
                    let _ = android_bridge::copy_to_clipboard(&text);
                    self.menus.message = Some("The game's details and the end of the log are copied. Paste them in your report and fill in what happens.".into());
                }
            }
            Action::CopyDiagnosticReport => {
                let compat = self.menus.vulkan_compat.as_ref().map(|c| c.summary());
                let mut text = report::diagnostic_summary(
                    self.game.as_ref().map(|g| (g.name.as_str(), &g.system)),
                    compat.as_deref(),
                    &self.menus.gpu_name,
                );
                if let Some(line) = self.menus.rom_check.report_line() {
                    text = format!("{line}\n{text}");
                }
                if let Some(gui) = &self.gui {
                    gui.ctx.copy_text(text.clone());
                }
                let _ = android_bridge::copy_to_clipboard(&text);
                self.menus.toast = Some(("Diagnostic report copied to clipboard.".into(), Instant::now()));
            }
            Action::OpenTextureDumpFolder => match &self.data_dir {
                Some(data_dir) => {
                    let dir = texture_dump_dir(data_dir, self.active_mod_program_id());
                    let _ = std::fs::create_dir_all(&dir);
                    show_folder(&dir);
                }
                None => self.menus.message = Some("No data directory configured.".into()),
            },
            Action::VerifyRom => {
                let path = self
                    .game
                    .as_ref()
                    .map(|g| g.path.clone())
                    .or_else(|| self.settings.rom_path.as_ref().filter(|p| p.is_file()).cloned())
                    .or_else(|| self.data_dir.as_deref().and_then(find_imported_kiu_rom));
                match path {
                    Some(path) => self.menus.rom_check.start(path),
                    None => self.menus.message = Some("No game file to check yet. Select your ROM first.".into()),
                }
            }
            Action::CancelVerifyRom => self.menus.rom_check.cancel(),
            Action::ShareDiagnosticLog => {
                if let Some(dir) = &self.data_dir {
                    let log_path = report::log_file_path(dir);
                    if !log_path.is_file() {
                        report::to_file(dir);
                    }
                    if android_bridge::share_log_file(&log_path) {
                        self.menus.toast = Some(("Opened Android share sheet for zakuro.log.".into(), Instant::now()));
                    } else {
                        show_folder(dir);
                    }
                } else {
                    self.menus.message = Some("No data directory available for zakuro.log.".into());
                }
            }
            Action::PickCustomVulkanDriver => {
                if !android_bridge::open_custom_driver_picker() {
                    self.menus.toast = Some(("Custom Vulkan driver picker is only available on Android.".into(), Instant::now()));
                }
            }
            Action::ResetCustomVulkanDriver => {
                self.settings.android_custom_driver_path = None;
                self.settings.android_custom_driver_name = None;
                self.settings.save();
                zakuro_gpu::set_custom_vulkan_driver_with_name(None, None);
                self.menus.toast = Some(("Reset to system Vulkan driver. Restart app to apply.".into(), Instant::now()));
            }
            Action::ImportVoicePack => {
                self.open_picker(PendingDialogKind::ImportVoicePack);
            }
            Action::RemoveVoicePack => {
                if let Some(data_dir) = self.data_dir.clone() {
                    let program_id = self.active_mod_program_id();
                    match voice_pack::remove_voice_pack(&data_dir, program_id) {
                        Ok(()) => {
                            let was_jp = self.settings.voice_language == VoiceLanguage::Japanese;
                            self.settings.voice_language = VoiceLanguage::English;
                            self.settings.save();
                            self.menus.voice_pack.installed = None;
                            self.menus.voice_pack.pending_delete = None;
                            if was_jp && self.game.is_some() {
                                self.menus.voice_pack.restart_needed = true;
                            }
                            self.menus.voice_pack.notice = Some((
                                false,
                                "Removed Japanese voice pack. Switched back to English voices.".to_owned(),
                            ));
                        }
                        Err(err) => {
                            self.menus.voice_pack.notice = Some((true, err));
                        }
                    }
                }
            }
            Action::DeleteVoicePackSourceRom => {
                if let Some((src_path, size_bytes)) = self.menus.voice_pack.pending_delete.take() {
                    let primary = self
                        .game
                        .as_ref()
                        .map(|g| g.path.clone())
                        .or_else(|| self.settings.rom_path.clone());
                    match voice_pack::delete_source_rom(&src_path, primary.as_deref()) {
                        Ok(()) => {
                            let msg = format!(
                                "Deleted source ROM ({}) — freed {}.",
                                src_path
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or("ROM"),
                                voice_pack::format_size(size_bytes)
                            );
                            self.menus.voice_pack.notice = Some((false, msg.clone()));
                            self.menus.toast = Some((msg, Instant::now()));
                        }
                        Err(err) => {
                            self.menus.voice_pack.notice = Some((true, err));
                        }
                    }
                }
            }
            Action::DismissVoicePackDeletePrompt => {
                self.menus.voice_pack.pending_delete = None;
            }
            Action::OpenExternalUrl(url) => {
                open_external_url(&url);
            }
            Action::OpenModsCatalog => {
                self.refresh_mods_ui();
                self.menus.settings_tab = menus::SettingsTab::Mods;
                self.menus.mods.catalog_open = true;
                if self.menus.mods.worker.catalog.is_none()
                    && !self.menus.mods.worker.catalog_loading
                {
                    self.menus.mods.worker.start_catalog_fetch();
                }
            }
            #[cfg(not(target_os = "horizon"))]
            Action::TestAchievementPopup => {
                if let Some(def) = achievements::by_event("ch01_clear") {
                    let ranked = self.menus.achievements.store.session_casual().is_none();
                    self.menus.achievements.toasts.enqueue_preview(def, ranked);
                }
            }
            Action::Cheat(index, on) => {
                if self.in_multiplayer_session() {
                    self.menus.cheats_open = false;
                    self.menus.toast = Some(("Cheats are disabled in multiplayer.".into(), Instant::now()));
                    return;
                }
                let Some(game) = &mut self.game else { return };
                let program_id = game.system.title.as_ref().map_or(0, |title| title.program_id());
                let Some(cheat) = game.system.cheats.get_mut(index) else { return };
                cheat.enabled = on;
                let is_builtin = cheat.builtin;
                log::info!("{} {} {}", if is_builtin { "enhancement" } else { "cheat" }, cheat.name, if on { "on" } else { "off" });
                if is_builtin {
                    // an enhancement stays on for the game in the settings
                    let names = self.settings.enhancements.entry(format!("{program_id:016X}")).or_default();
                    names.retain(|name| *name != cheat.name);
                    if on {
                        names.push(cheat.name.clone());
                    }
                    self.settings.save();
                } else {
                    #[cfg(not(target_os = "horizon"))]
                    if on {
                        game.recomp_ach.casual("cheats");
                        self.menus.achievements.store.mark_session_casual("cheats");
                    }
                    self.save_cheats();
                }
            }
            Action::AddCheat(name, code) => {
                if self.in_multiplayer_session() {
                    self.menus.cheats_open = false;
                    self.menus.toast = Some(("Cheats are disabled in multiplayer.".into(), Instant::now()));
                    return;
                }
                let lines: Vec<String> = code.lines().map(str::trim).filter(|line| !line.is_empty()).map(str::to_owned).collect();
                if lines.iter().any(|line| !zakuro_core::cheats::is_code(line)) {
                    self.menus.message = Some("Some of those lines aren't codes like 00000000 00000000, the cheat skips them.".into());
                }
                if let Some(game) = &mut self.game {
                    let name = match name.trim() {
                        "" => format!("Cheat {}", game.system.cheats.len() + 1),
                        name => name.to_owned(),
                    };
                    let mut cheat = zakuro_core::cheats::Cheat::new(&name, lines, Vec::new());
                    cheat.enabled = true;
                    game.system.cheats.push(cheat);
                    #[cfg(not(target_os = "horizon"))]
                    {
                        game.recomp_ach.casual("cheats");
                        self.menus.achievements.store.mark_session_casual("cheats");
                    }
                }
                self.save_cheats();
            }
            Action::ReloadCheats => {
                if self.in_multiplayer_session() {
                    self.menus.cheats_open = false;
                    self.menus.toast = Some(("Cheats are disabled in multiplayer.".into(), Instant::now()));
                    return;
                }
                if let (Some(path), Some(game)) = (self.cheats_path(), &mut self.game) {
                    let enhancements: Vec<_> = game.system.cheats.drain(..).filter(|cheat| cheat.builtin).collect();
                    game.system.cheats = zakuro_core::cheats::load(&path);
                    game.system.cheats.extend(enhancements);
                    #[cfg(not(target_os = "horizon"))]
                    if game.system.cheats.iter().any(|cheat| cheat.enabled && !cheat.builtin) {
                        game.recomp_ach.casual("cheats");
                        self.menus.achievements.store.mark_session_casual("cheats");
                    }
                }
            }
            Action::CheatsFolder => {
                if let Some(folder) = self.cheats_path().and_then(|path| path.parent().map(Path::to_owned)) {
                    match std::fs::create_dir_all(&folder) {
                        Ok(()) => show_folder(&folder),
                        Err(error) => self.menus.message = Some(format!("The cheats folder can't be made: {error}")),
                    }
                }
            }
            Action::ImportModArchive => {
                self.open_picker(PendingDialogKind::ImportModArchive);
            }
            Action::ImportModFolder => {
                self.open_picker(PendingDialogKind::ImportModFolder);
            }
            Action::ImportModUrl(url) => {
                if let Some(data_dir) = self.data_dir.clone() {
                    let program_id = self.active_mod_program_id();
                    self.menus.mods.notice = None;
                    self.menus.mods.worker.start_url_fetch(data_dir, program_id, url);
                } else {
                    self.menus.mods.notice = Some((true, "No data directory configured.".to_owned()));
                }
            }
            Action::InstallRemoteModFile(idx) => {
                if let Some(data_dir) = self.data_dir.clone() {
                    let program_id = self.active_mod_program_id();
                    if let mod_manager::ModWorkerState::ChooseRemoteFile(meta) = self.menus.mods.worker.state.clone() {
                        self.menus.mods.notice = None;
                        self.menus.mods.worker.start_remote_file_install(data_dir, program_id, meta, idx);
                    }
                }
            }
            Action::CancelModImport => {
                if matches!(self.menus.mods.worker.state, mod_manager::ModWorkerState::ChooseRemoteFile(_)) {
                    self.menus.mods.worker.state = mod_manager::ModWorkerState::Idle;
                } else {
                    self.menus.mods.worker.cancel();
                }
            }
            Action::RefreshGameBananaCatalog => {
                self.menus.mods.worker.start_catalog_fetch();
            }
            Action::OpenModsFolder => {
                if let Some(data_dir) = &self.data_dir {
                    let folder = zakuro_core::mods::dir(data_dir, self.active_mod_program_id());
                    let made = std::fs::create_dir_all(folder.join("library"))
                        .and_then(|()| std::fs::create_dir_all(folder.join("romfs")))
                        .and_then(|()| std::fs::create_dir_all(folder.join("textures")));
                    match made {
                        Ok(()) => show_folder(&folder),
                        Err(error) => self.menus.mods.notice = Some((true, format!("Could not open mods folder: {error}"))),
                    }
                }
            }
            Action::OpenModEntryFolder(id) => {
                if let Some(data_dir) = &self.data_dir {
                    let folder = zakuro_core::mods::entry_dir(data_dir, self.active_mod_program_id(), &id);
                    if folder.is_dir() {
                        show_folder(&folder);
                    } else {
                        self.menus.mods.notice = Some((true, "Mod folder no longer exists on disk.".to_owned()));
                        self.refresh_mods_ui();
                    }
                }
            }
            Action::ToggleMod(id, enabled) => {
                if let Some(data_dir) = self.data_dir.clone() {
                    let program_id = self.active_mod_program_id();
                    match mod_manager::set_mod_enabled(&data_dir, program_id, &id, enabled) {
                        Ok(entry) => {
                            if entry.has_romfs || entry.has_exefs {
                                self.menus.mods.worker.romfs_restart_needed = true;
                            }
                            if entry.has_textures {
                                self.hot_reload_texture_packs();
                            }
                            let state_word = if enabled { "Enabled" } else { "Disabled" };
                            self.menus.mods.notice = Some((false, format!("{state_word} '{}'.", entry.name)));
                            self.refresh_mods_ui();
                        }
                        Err(err) => {
                            self.menus.mods.notice = Some((true, err));
                            self.refresh_mods_ui();
                        }
                    }
                }
            }
            Action::MoveModPriority(id, delta) => {
                if let Some(data_dir) = self.data_dir.clone() {
                    let program_id = self.active_mod_program_id();
                    let moved_entry = self.menus.mods.manifest.mods.iter().find(|m| m.id == id).cloned();
                    match mod_manager::move_mod_priority(&data_dir, program_id, &id, delta) {
                        Ok(true) => {
                            if let Some(entry) = moved_entry {
                                if entry.has_romfs || entry.has_exefs {
                                    self.menus.mods.worker.romfs_restart_needed = true;
                                }
                                if entry.has_textures {
                                    self.hot_reload_texture_packs();
                                }
                            }
                            self.refresh_mods_ui();
                        }
                        Ok(false) => {}
                        Err(err) => {
                            self.menus.mods.notice = Some((true, err));
                        }
                    }
                }
            }
            Action::RemoveMod(id) => {
                if let Some(data_dir) = self.data_dir.clone() {
                    let program_id = self.active_mod_program_id();
                    match mod_manager::remove_mod(&data_dir, program_id, &id) {
                        Ok(entry) => {
                            if entry.has_romfs || entry.has_exefs {
                                self.menus.mods.worker.romfs_restart_needed = true;
                            }
                            if entry.has_textures {
                                self.hot_reload_texture_packs();
                            }
                            self.menus.mods.notice = Some((false, format!("Removed '{}'.", entry.name)));
                            self.refresh_mods_ui();
                        }
                        Err(err) => {
                            self.menus.mods.notice = Some((true, err));
                            self.refresh_mods_ui();
                        }
                    }
                }
            }
            Action::MigrateLooseMods => {
                if let Some(data_dir) = self.data_dir.clone() {
                    let program_id = self.active_mod_program_id();
                    match mod_manager::migrate_loose_mods(&data_dir, program_id) {
                        Ok(entries) => {
                            let has_tex = entries.iter().any(|e| e.has_textures);
                            let has_rom = entries.iter().any(|e| e.has_romfs || e.has_exefs);
                            if has_tex {
                                self.hot_reload_texture_packs();
                            }
                            if has_rom {
                                self.menus.mods.worker.romfs_restart_needed = true;
                            }
                            let msg = if entries.is_empty() {
                                "No loose mod files found to migrate.".to_owned()
                            } else {
                                let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
                                format!("Moved into Mod Library: {}.", names.join(", "))
                            };
                            self.menus.mods.notice = Some((false, msg));
                            self.refresh_mods_ui();
                        }
                        Err(err) => {
                            self.menus.mods.notice = Some((true, err));
                        }
                    }
                }
            }
            Action::OpenModsTab => {
                self.refresh_mods_ui();
                self.menus.tab_dir = if menus::SettingsTab::Mods.index() >= self.menus.settings_tab.index() {
                    1.0
                } else {
                    -1.0
                };
                self.menus.settings_tab = menus::SettingsTab::Mods;
                self.menus.tab_anim = 0.0;
                self.menus.rebinding = None;
                self.menus.rebind_capture.clear();
                self.menus.rebinding_pad = None;
            }
            Action::Quit => {
                self.begin_exit(event_loop);
            }
            Action::Settings => self.apply_settings(),
            Action::Keyboard(text, button) => {
                if let Some(game) = &mut self.game {
                    game.system.answer_keyboard(&text, button);
                }
            }
        }
    }

    fn active_mod_program_id(&self) -> u64 {
        if let Some(pid) = self
            .game
            .as_ref()
            .and_then(|g| g.system.title.as_ref())
            .map(|t| t.program_id())
        {
            return pid;
        }
        self.menus
            .kiu_program_id
            .unwrap_or(kiu_common::KIU_USA_PROGRAM_ID)
    }

    fn refresh_mods_ui(&mut self) {
        let program_id = self.active_mod_program_id();
        if let Some(data_dir) = &self.data_dir {
            self.menus.mods.manifest = zakuro_core::mods::load_manifest(data_dir, program_id);
            let (loose_tex, loose_rom) = zakuro_core::mods::loose_mods_status(data_dir, program_id);
            self.menus.mods.loose_textures = loose_tex;
            self.menus.mods.loose_romfs = loose_rom;
            self.menus.voice_pack.installed = voice_pack::load_meta(data_dir, program_id);
        }
        if let Some(game) = &self.game {
            self.menus.mods.active_texture_count = game.system.active_texture_pack_count();
            self.menus.mods.active_romfs_summary = game
                .system
                .title
                .as_ref()
                .and_then(|t| t.layered_changes())
                .map(|c| zakuro_core::mods::LaySummary {
                    replaced: c.replaced,
                    added: c.added,
                    patched: c.patched,
                    removed: c.removed,
                })
                .unwrap_or_default();
        }
    }

    /// starts or stops dumping textures as the setting and the running game
    /// change. starting clears the texture cache, so what is already on
    /// screen is dumped too.
    fn sync_texture_dump(&mut self) {
        let want = if self.settings.dump_textures && self.data_dir.is_some() {
            self.game.as_ref().and_then(|g| g.system.title.as_ref()).map(|t| t.program_id())
        } else {
            None
        };
        if want == self.texture_dump_for {
            return;
        }
        self.texture_dump_for = want;
        let dir = want.zip(self.data_dir.as_deref()).map(|(pid, data_dir)| texture_dump_dir(data_dir, pid));
        zakuro_gpu::pack::set_dump_dir(dir);
        if want.is_some() {
            self.hot_reload_texture_packs();
        }
    }

    fn hot_reload_texture_packs(&mut self) {
        if let Some(game) = &mut self.game {
            let count = game.system.reload_texture_packs(self.settings.texture_packs);
            self.menus.mods.active_texture_count = count;
            log::info!("mods: live-reloaded texture packs ({count} textures active)");
        }
    }

    fn poll_rom_check(&mut self) {
        let Some((_, outcome)) = self.menus.rom_check.poll() else {
            return;
        };
        let toast = match outcome {
            Ok(checked) if checked.report.cancelled => "ROM check cancelled.".to_owned(),
            Ok(checked) if checked.report.is_damaged() => {
                "ROM check: the game file is damaged. See Settings → System.".to_owned()
            }
            Ok(checked) if checked.report.is_good() => match checked.release {
                kiu_common::ReleaseMatch::Official(r) => format!("ROM check: intact, official {} release.", r.name),
                _ => "ROM check: the game file is intact.".to_owned(),
            },
            Ok(_) => "ROM check: this game file has no checksums to check.".to_owned(),
            Err(error) => format!("ROM check failed: {error}"),
        };
        self.menus.toast = Some((toast, Instant::now()));
    }

    fn poll_voice_pack_worker(&mut self) {
        let Some(result) = self.menus.voice_pack.worker.poll() else {
            return;
        };
        match result {
            Ok(ok) => {
                let msg = format!(
                    "Imported Japanese voice pack ({} files · {}). Switched Voice Language to Japanese (Undub).",
                    ok.meta.file_count,
                    voice_pack::format_size(ok.meta.size_bytes)
                );
                self.menus.voice_pack.installed = Some(ok.meta);
                self.menus.voice_pack.notice = Some((false, msg));
                if ok.can_delete_source && ok.source_size_bytes > 0 {
                    self.menus.voice_pack.pending_delete =
                        Some((ok.source_path, ok.source_size_bytes));
                }
                self.settings.voice_language = VoiceLanguage::Japanese;
                self.settings.save();
                if self.game.is_some() {
                    self.menus.voice_pack.restart_needed = true;
                }
                self.menus.toast = Some((
                    "Japanese voice pack installed! Reset game to apply.".into(),
                    Instant::now(),
                ));
            }
            Err(err) => {
                self.menus.voice_pack.notice = Some((true, err));
            }
        }
    }

    fn poll_mod_worker(&mut self) {
        let events = self.menus.mods.worker.poll();
        if events.is_empty() {
            return;
        }
        for event in events {
            match event {
                mod_manager::ModWorkerEvent::Installed(entry) => {
                    self.menus.mods.worker.url_input.clear();
                    if entry.has_textures {
                        self.hot_reload_texture_packs();
                    }
                    let mut note = format!("Installed '{}' ({} files).", entry.name, entry.file_count);
                    if entry.has_textures && !entry.has_romfs && !entry.has_exefs {
                        note.push_str(" Applied live!");
                    } else if entry.has_romfs || entry.has_exefs {
                        note.push_str(" Click 'Apply & Reset Game' to load RomFS/code changes.");
                    }
                    self.menus.mods.notice = Some((false, note.clone()));
                    self.menus.toast = Some((format!("Mod installed: {}", entry.name), Instant::now()));
                    self.refresh_mods_ui();
                }
                mod_manager::ModWorkerEvent::CatalogLoaded(_) => {}
                mod_manager::ModWorkerEvent::CatalogError(err) => {
                    self.menus.mods.notice = Some((true, format!("GameBanana catalog failed: {err}")));
                }
                mod_manager::ModWorkerEvent::Notice(msg) => {
                    self.menus.mods.notice = Some((false, msg));
                }
                mod_manager::ModWorkerEvent::Error(err) => {
                    self.menus.mods.notice = Some((true, err));
                }
            }
        }
    }

    fn sync_touch_overlay(&mut self) {
        let overlay_blocking = self.menus_blocking_game()
            || self.menus.message.is_some()
            || self.menus.compiler_offer.is_some()
            || self.game.as_ref().is_some_and(|g| g.system.keyboard_request().is_some());
        let (in_battle, game_mode) = match &self.game {
            Some(game) => {
                let battle = game.is_kiu
                    && game.replay.is_none()
                    && !self.paused
                    && game.out_of_play <= IN_PLAY_QUIET
                    && game.game_mode != 0;
                (battle, if battle { game.game_mode } else { 0 })
            }
            None => (false, 0),
        };
        let allow_overlay = cfg!(target_os = "android") || self.settings.touch_overlay == TouchOverlayMode::AlwaysOn;
        let visible = allow_overlay
            && touch_overlay::TouchOverlay::should_show(
                self.settings.touch_overlay,
                in_battle,
                self.gamepads.is_active(),
                overlay_blocking,
            );
        let (logical_size, native_scale, ui_scale) = match &self.window {
            Some(w) => {
                let s = w.inner_size();
                let native_sf = w.scale_factor().max(0.25) as f32;
                let ui_sf = self.gui.as_ref().map(Gui::pixels_per_point).unwrap_or(native_sf).max(0.25);
                ((s.width as f32 / ui_sf, s.height as f32 / ui_sf), native_sf, ui_sf)
            }
            None => ((960.0, 540.0), 1.0, 1.0),
        };
        let powers_hud_rect = if visible && matches!(game_mode, input::GAME_ON_FOOT | input::GAME_FLYING) {
            let hud_mode = if game_mode == input::GAME_FLYING {
                settings::HudCombatMode::Air
            } else {
                settings::HudCombatMode::Ground
            };
            let gpu_cfg = self.settings.hud.to_gpu_config(hud_mode);
            if gpu_cfg.show_powers {
                self.window.as_ref().and_then(|w| {
                    let s = w.inner_size();
                    let eff_w = self.effective_top_width();
                    let (top_vp, _) = layout(s.width, s.height, self.screens(), eff_w, self.settings.integer_scale);
                    let top = top_vp?;
                    if top.width <= 1.0 || top.height <= 1.0 {
                        return None;
                    }
                    let aspect = (eff_w / 240.0).max(5.0 / 3.0);
                    let scale_x = ((5.0 / 3.0) / aspect).clamp(0.4, 1.0);
                    let (_, [px, py, pw, ph]) = zakuro_gpu::hud::resolve_island_for_config(
                        zakuro_gpu::hud::HudIslandKind::Powers,
                        &gpu_cfg,
                        scale_x,
                    );
                    let top_x = top.x / ui_scale;
                    let top_y = top.y / ui_scale;
                    let top_w = top.width / ui_scale;
                    let top_h = top.height / ui_scale;
                    Some([
                        top_x + (px / 400.0) * top_w,
                        top_y + (py / 240.0) * top_h,
                        top_x + ((px + pw) / 400.0) * top_w,
                        top_y + ((py + ph) / 240.0) * top_h,
                    ])
                })
            } else {
                None
            }
        } else {
            None
        };
        let touch_layout = touch_overlay::TouchLayoutConfig {
            safe_insets: touch_safe_insets(native_scale, ui_scale),
            scale: self.settings.touch_scale,
            opacity: self.settings.touch_opacity,
            left_handed: self.settings.touch_left_handed,
            separate_fire: self.settings.touch_separate_fire,
            show_sprint_pill: self.settings.touch_show_sprint_pill,
            show_free_cam_pill: self.settings.touch_show_free_cam_pill,
            powers_hud_rect,
        };
        self.touch_overlay.sync_state(visible, logical_size, game_mode, touch_layout);
    }

    /// Immediately releases cursor grab, silences audio, and hides the desktop window
    /// before leaving the winit event loop so teardown (Vulkan pipeline cache flush,
    /// GPU/SDL3/HIDAPI cleanup) never leaves a frozen window sitting on screen.
    fn begin_exit(&mut self, event_loop: &ActiveEventLoop) {
        self.flush_pending_zoom_save();
        self.set_mouse_aim(None);
        if let Some(audio) = &self.audio {
            audio.hold();
        }
        #[cfg(not(target_os = "android"))]
        if let Some(window) = &self.window {
            window.set_visible(false);
        }
        event_loop.exit();
    }

    fn step(&mut self, event_loop: &ActiveEventLoop) {
        if self.stop {
            self.begin_exit(event_loop);
            return;
        }
        if self.surface_suspended {
            return;
        }
        let now = Instant::now();
        if self.zoom_save_deadline.is_some_and(|d| now >= d) {
            self.flush_pending_zoom_save();
        }
        if now > self.next_frame + CATCH_UP_LIMIT {
            self.next_frame = now;
        }
        if self.kiu_mode {
            self.poll_kiu_compile();
            self.updater.maybe_auto_check(
                self.settings.check_updates_on_startup,
                self.settings.update_prereleases,
                self.data_dir.as_deref(),
            );
            if let Some(toast) = self.updater.poll() {
                self.menus.toast = Some((toast, Instant::now()));
            }
            self.menus.update_state = self.updater.state().clone();
        } else {
            self.library.poll();
        }
        self.poll_android_launch_rom();
        self.poll_file_dialog();
        self.poll_storage_jobs();
        self.poll_mod_worker();
        self.poll_voice_pack_worker();
        self.poll_rom_check();
        self.sync_texture_dump();
        if std::mem::take(&mut self.prompts_stale) {
            self.sync_button_prompts();
        }
        self.poll_jobs();
        self.poll_gamepads();
        if android_bridge::poll_back_pressed() {
            if self.menus.message.is_some() {
                self.menus.message = None;
                self.menus.report = None;
            } else if self.menus.options_open {
                self.menus.options_open = false;
            } else if self.menus.settings_open {
                self.menus.settings_open = false;
            } else if {
                #[cfg(not(target_os = "horizon"))]
                {
                    self.menus.achievements_open
                }
                #[cfg(target_os = "horizon")]
                {
                    false
                }
            } {
                #[cfg(not(target_os = "horizon"))]
                {
                    self.menus.achievements_open = false;
                }
            } else if self.menus.cheats_open {
                self.menus.cheats_open = false;
            } else if self.menus.multiplayer_open {
                self.menus.multiplayer_open = false;
            } else if self.game.is_some() {
                self.menus.menu_open = !self.menus.menu_open;
                self.keyboard.release();
                self.touch_overlay.reset();
            }
        }
        self.sync_touch_overlay();
        self.poll_room_connect();
        self.poll_ws_public_rooms();
        self.poll_public_rooms();
        self.sync_cursor_visibility();
        // a room that went away takes the game's local wireless with it
        if self.room.as_ref().is_some_and(|room| !room.open()) {
            let reason = self.room.as_ref().and_then(|room| room.disconnect_reason());
            self.leave_room();
            self.menus.message = Some(
                reason.unwrap_or_else(|| "The room closed, or the connection to it was lost.".into()),
            );
        } else if let Some(room) = &self.room {
            let game_name = self.game.as_ref().map_or("", |g| g.name.as_str());
            room.update_advertiser(game_name);
        }
        self.download_play();
        if !cfg!(target_os = "android") {
            let activity = self.game.as_ref().filter(|_| self.settings.discord_presence).map(|game| {
                if game.is_kiu {
                    discord::build_kiu_activity(
                        game.kiu.on_title,
                        game.kiu.layout,
                        game.out_of_play <= IN_PLAY_QUIET,
                        self.paused || self.menus.menu_open || self.menus.settings_open || self.menus.options_open,
                        game.game_mode,
                        game.detected_stage,
                        self.room.is_some(),
                        game.started,
                    )
                } else {
                    discord::Activity {
                        details: if game.name.is_empty() {
                            "In Game".to_owned()
                        } else {
                            format!("Playing {}", game.name)
                        },
                        state: self.room.as_ref().map(|_| "Online Room".to_owned()),
                        since: game.started,
                    }
                }
            });
            self.presence.show(activity);
        }
        #[cfg(not(target_os = "horizon"))]
        if let Some(game) = &mut self.game {
            if game.is_kiu && game.recomp_ach.is_active() {
                let activity = discord::build_kiu_activity(
                    game.kiu.on_title,
                    game.kiu.layout,
                    game.out_of_play <= IN_PLAY_QUIET,
                    self.paused || self.menus.menu_open || self.menus.settings_open || self.menus.options_open,
                    game.game_mode,
                    game.detected_stage,
                    self.room.is_some(),
                    game.started,
                );
                let text = recomp_ach::format_kiu_presence(&activity);
                game.recomp_ach.presence(&text);
            }
        }

        // In scripted replay mode, optionally auto-answer the 3DS software keyboard when ZAKURO_KEYBOARD is set.
        if let Some(game) = &mut self.game {
            if game.replay.is_some() {
                if let Some(req) = game.system.keyboard_request() {
                    if let Ok(typed) = std::env::var("ZAKURO_KEYBOARD") {
                        let confirm = req.buttons.len().saturating_sub(1);
                        game.system.answer_keyboard(&typed, confirm);
                    }
                }
            }
        }

        // a game waiting on its keyboard waits for the user, not running
        let typing = self.keyboard_open();
        self.sync_android_ime();
        let mp_live = self.in_multiplayer_session();
        if mp_live && self.paused {
            self.paused = false;
        }
        let playing = should_step_emulation(
            self.game.is_some(),
            self.paused,
            self.menus.menu_open,
            self.menus.settings_open,
            self.menus.options_open,
            typing,
            mp_live,
        );
        if !playing {
            self.gamepads.discard_gyro_delta();
        }
        // Tab or a controller's right trigger, or the right stick's click
        // while ZR has the trigger, whichever no button of the console's is on
        let is_kiu = self.game.as_ref().is_some_and(|game| game.is_kiu);
        let free = |button: gilrs::Button| {
            (!is_kiu || !matches!(button, gilrs::Button::RightThumb | gilrs::Button::RightTrigger2))
                && self.live_pad.map().iter().all(|&(_, bound)| bound != button)
        };
        let trigger = [gilrs::Button::RightTrigger2, gilrs::Button::RightThumb].into_iter().find(|&button| free(button));
        let fast = playing
            && !mp_live
            && (self.fast_forward_key || trigger.is_some_and(|trigger| self.gamepads.holding(trigger)));
        if fast {
            // the output waits out fast forward rather than run dry
            if let Some(audio) = &self.audio {
                audio.hold();
            }
        }
        if fast != self.fast_forwarding {
            self.fast_forwarding = fast;
            if !fast {
                // back at the console's pace, with no sound piled up
                if let Some(audio) = &self.audio {
                    audio.clear();
                }
                self.next_frame = Instant::now();
            }
        }
        let fps_limit = self.settings.fps_limit;
        let coupled_60 = !fast && fps_limit == FpsLimit::Fps60;
        let mut coupled_60_slept = false;

        if fast || coupled_60 {
            if playing {
                let start = Instant::now();
                self.emulate();
                self.spent.emulating.add(start.elapsed());
            } else {
                // a pause is no hitch, the next frame's spacing starts afresh
                self.last_emulated = None;
                self.last_coupled_present = None;
                if let Some(audio) = &self.audio {
                    // the sound stops with the game, which is not falling behind
                    audio.hold();
                }
            }

            let now = Instant::now();
            let waits = self.backend.as_ref().is_some_and(Backend::waits_for_display);
            // behind the schedule, showing the frame would wait on the display,
            // so it goes unshown, a few at most. a presenter that does not wait,
            // in mailbox mode, shows them all, a game that could not keep up
            // showed a fifth of its frames. fast forward shows them at the
            // console's frame rate, waiting on the display for no more.
            // with 60 Hz frame interpolation active, allow one FRAME_TIME of
            // odd/even pair slack so FIFO VSync does not drop every t = 0.5 frame.
            let interpolating = self.settings.frame_interpolation
                && self.game.as_ref().is_some_and(|g| g.system.gpu.interpolating());
            let showing_between = self.game.as_ref().is_some_and(|g| g.system.shows_between());
            let unshown = if fast {
                // nothing to wait for
                self.next_frame = now;
                now < self.next_shown
            } else {
                step_coupled_60_pacing(
                    now,
                    &mut self.next_frame,
                    playing,
                    waits,
                    self.skipped,
                    interpolating,
                    showing_between,
                )
            };
            if unshown {
                self.skipped += 1;
            } else {
                let sleep_before = coupled_60 && coupled_60_sleep_before_present(waits, self.monitor_refresh_mhz);
                if sleep_before {
                    let target = coupled_60_present_target(
                        self.next_frame,
                        self.last_coupled_present,
                        playing,
                        waits,
                        interpolating,
                        showing_between,
                    );
                    sleep_until_precise(target, playing);
                    coupled_60_slept = true;
                }
                self.skipped = 0;
                let start = Instant::now();
                let _ = self.present(event_loop, false);
                if coupled_60 {
                    self.last_coupled_present = Some(start);
                }
                // the next one a frame later, or right away after falling
                // behind, at the console's rate on average
                self.next_shown = (self.next_shown + FRAME_TIME).max(Instant::now() - FRAME_TIME);
                self.spent.showing.add(start.elapsed());
                self.shown += 1;
            }
        } else {
            // Decoupled emulation (locked to 1x 3DS VBlank rate ~59.83 Hz) and presentation
            // (30, 90, 120, 144, 165, 240 FPS, or Uncapped).
            let interval = present_interval_for(fps_limit, playing);
            let waits = self.backend.as_ref().is_some_and(Backend::waits_for_display);
            let mut presented = false;
            let mut skipped_redundant_present = false;
            // If a capped high-FPS present is already due right when an emulation
            // tick also becomes due, present first so a heavy even-VBlank `emulate()`
            // cannot delay this present into the next present tick and overwrite it in MAILBOX.
            // Skip the pre-emulate present once emulation is already >= half a frame
            // behind so heavy 60 Hz gameplay frames never starve emulation/audio on
            // MAILBOX/IMMEDIATE swapchains.
            if playing && fps_limit.is_high_fps() && interval.is_some() {
                let now = Instant::now();
                if now >= self.next_present && now < self.next_frame + FRAME_TIME / 2 {
                    self.skipped = 0;
                    let start = Instant::now();
                    if self.present(event_loop, true) {
                        presented = true;
                        if let Some(iv) = interval {
                            self.next_present = advance_present_deadline(self.next_present, start, Instant::now(), iv);
                        }
                        self.spent.showing.add(start.elapsed());
                        self.shown += 1;
                    }
                }
            }
            if playing {
                if Instant::now() >= self.next_frame {
                    let scheduled = self.next_frame;
                    let start = Instant::now();
                    self.emulate();
                    let after = Instant::now();
                    self.spent.emulating.add(after.saturating_duration_since(start));
                    self.next_frame = (scheduled + FRAME_TIME).max(after - FRAME_TIME);
                    if let Some(game) = &self.game {
                        let epoch = game.system.replay_epoch();
                        if epoch != self.replay_epoch {
                            // Anchor `replay_start` to when the newly committed 30 Hz
                            // replay tape actually becomes available (`after`), so `t`
                            // begins cleanly near `0.0` and glides through `0.0 -> 1.0`
                            // over the next 33.4 ms instead of skipping `[0.0, ~0.35)`
                            // due to `emulate()` duration.
                            self.replay_epoch = epoch;
                            self.replay_start = after;
                            self.last_replay_rendered = None;
                        }
                    }
                }
            } else {
                self.last_emulated = None;
                self.last_coupled_present = None;
                self.next_frame = Instant::now();
                self.last_replay_rendered = None;
                if let Some(audio) = &self.audio {
                    audio.hold();
                }
            }

            let now = Instant::now();
            let present_due = interval.is_none_or(|_| now >= self.next_present);
            let behind = playing && now > self.next_frame + FRAME_TIME / 2;
            if !presented && present_due {
                if skips_showing(playing, behind, waits, self.skipped) {
                    self.skipped += 1;
                } else {
                    self.skipped = 0;
                    let start = Instant::now();
                    if self.present(event_loop, playing && fps_limit.is_high_fps()) {
                        if let Some(iv) = interval {
                            self.next_present = advance_present_deadline(self.next_present, start, Instant::now(), iv);
                        }
                        self.spent.showing.add(start.elapsed());
                        self.shown += 1;
                    } else {
                        skipped_redundant_present = true;
                    }
                }
            }
            if skipped_redundant_present && playing {
                let wake = self.next_frame.min(Instant::now() + Duration::from_micros(500));
                sleep_until_precise(wake, true);
            }
        }

        if !self.stop {
            if let Some(limit) = std::env::var("ZAKURO_STOP_FRAME").ok().and_then(|v| v.parse::<u64>().ok()) {
                if self.game.as_ref().is_some_and(|game| game.frame >= limit) {
                    #[cfg(not(target_os = "horizon"))]
                    if zakuro_core::lockstep::is_enabled() {
                        let (blocks, insns) = zakuro_core::lockstep::stats();
                        log::info!("lockstep: verified {blocks} blocks ({insns} guest insns), 0 mismatches");
                    }
                    self.stop = true;
                }
            }
        }

        if self.last_title_update.elapsed() >= Duration::from_millis(500) {
            let shown_count = self.shown;
            let shown = self.shown as f32 / self.last_title_update.elapsed().as_secs_f32();
            self.shown_fps = shown;
            self.shown = 0;
            self.last_title_update = Instant::now();
            if let Some(probes) = zakuro_gpu::stats::probe_report(shown_count as u64) {
                log::info!(target: "zakuro::probe", "{shown:.0} shown/s, per shown picture (ms): {probes}");
            }
            if let Some(game) = &self.game {
                let Spent { emulating, showing } = std::mem::take(&mut self.spent);
                log::debug!(
                    target: "zakuro::fps",
                    "{:.1} frames emulated and {shown:.1} shown a second, emulating took {emulating}, showing {showing}",
                    game.fps
                );
            }
            if let Some(window) = &self.window {
                let status = self.game.as_ref().map(|game| game.system.status_line());
                let title = if self.kiu_mode {
                    match status.as_deref() {
                        Some(status) => format!("{KIU_WINDOW_TITLE} - {status}"),
                        None => KIU_WINDOW_TITLE.to_owned(),
                    }
                } else {
                    let game = self.game.as_ref().zip(status.as_deref()).map(|(game, status)| (game.name.as_str(), status));
                    window_title(self.linked.is_some(), game)
                };
                window.set_title(&title);
            }
            let underruns = self.audio.as_ref().map_or(0, |audio| audio.take_underruns());
            if underruns > 0 && playing {
                log::warn!("the sound ran dry {underruns} times, the emulation is falling behind");
            }
            if !fast {
                let in_multiplayer = self.room.is_some();
                if !in_multiplayer {
                    let was_throttled = self.interp_load_guard.is_throttled(Instant::now());
                    self.interp_load_guard.reset();
                    if was_throttled {
                        if let Some(game) = &mut self.game {
                            if !game.is_kiu
                                && wants_gpu_interpolation(
                                    self.settings.frame_interpolation,
                                    self.settings.fps_limit,
                                    false,
                                )
                            {
                                let on = game.system.set_interpolation(true);
                                game.system.set_interpolation_replay(on && self.settings.fps_limit.is_high_fps());
                            }
                        }
                    }
                } else {
                    let now = Instant::now();
                    let emu_fps = self.game.as_ref().map(|g| g.fps);
                    let currently_interpolating = self
                        .game
                        .as_ref()
                        .is_some_and(|g| g.system.gpu.interpolating());
                    let was_throttled = self.interp_load_guard.is_throttled(now);
                    if let Some(secs) = self.interp_load_guard.record_sample(
                        now,
                        playing,
                        currently_interpolating,
                        underruns,
                        emu_fps,
                    ) {
                        log::warn!(
                            "multiplayer: frame interpolation temporarily paused for {secs}s to keep 100% emulation speed (emu_fps={:.1}, underruns={underruns})",
                            emu_fps.unwrap_or(0.0)
                        );
                        if let Some(game) = &mut self.game {
                            if game.system.gpu.interpolating() {
                                game.system.set_interpolation(false);
                                game.system.set_interpolation_replay(false);
                            }
                        }
                    } else if was_throttled && !self.interp_load_guard.is_throttled(now) {
                        // Cooldown expired: non-KIU titles restore interpolation immediately here
                        // (KIU restores automatically on the next battle frame in `emulate()`).
                        if let Some(game) = &mut self.game {
                            if !game.is_kiu
                                && wants_gpu_interpolation(
                                    self.settings.frame_interpolation,
                                    self.settings.fps_limit,
                                    false,
                                )
                            {
                                let on = game.system.set_interpolation(true);
                                game.system.set_interpolation_replay(on && self.settings.fps_limit.is_high_fps());
                            }
                        }
                    }
                }
            }
        }

        if !fast {
            if coupled_60 {
                if !coupled_60_slept {
                    sleep_until_precise(self.next_frame, playing);
                }
            } else if let Some(_) = present_interval_for(fps_limit, playing) {
                let wake = if playing { self.next_frame.min(self.next_present) } else { self.next_present };
                sleep_until_precise(wake, playing && (fps_limit.is_high_fps() || self.settings.frame_interpolation));
            }
        }
    }

    /// runs one frame of the game.
    fn emulate(&mut self) {
        if cfg!(target_os = "android") && self.active_secondary_screen() != self.android_secondary_active {
            self.apply_layout();
        }
        // what game overrides say the game is doing picks the mouse aim mode,
        // see input::GAME_ON_FOOT; not while the window or a menu has it
        let has_secondary = self.active_secondary_screen().is_some();
        let (said, is_kiu, kiu_pre) = match &mut self.game {
            Some(game) => {
                let said = std::mem::take(&mut game.system.memory.host_mailbox[3]);
                let kiu_pre = if game.is_kiu && self.layout == Screens::Auto && !has_secondary {
                    let toggle = std::mem::take(&mut game.toggle_bottom_pressed);
                    let flags = game.system.gpu.flags();
                    let pre = game.kiu.pre_frame(&flags, &mut game.system.memory, said, toggle);
                    game.system.set_together_state(
                        pre.together_menu,
                        pre.together_hud,
                        pre.together_sub,
                        pre.together_dialog,
                    );
                    if pre.reset_interpolation {
                        game.system.reset_interpolation();
                    }
                    Some(pre)
                } else {
                    if game.is_kiu {
                        game.system.set_together_state(false, false, 0, false);
                        // Non-Auto screen layouts (TopOnly, LargeTop, SideBySide, Stacked, BottomOnly)
                        // and physical dual-screen mode do not run merged 16:9 hub presenters, so
                        // bypass KIU merged-menu vertex warps and chroma-key canvas rewrites.
                        game.system
                            .gpu
                            .flags()
                            .menu_override
                            .store(true, std::sync::atomic::Ordering::Relaxed);
                        let htp = kiu_common::read_guest_how_to_play(&mut game.system.memory);
                        game.kiu.how_to_play = htp;
                        if htp.is_none() {
                            game.kiu.how_to_play_skip_frames = 0;
                        }
                    }
                    None
                };
                (said, game.is_kiu, kiu_pre)
            }
            None => (0, false, None),
        };

        let kiu_paused = kiu_pre.is_some_and(|pre| pre.on_pause);
        if kiu_paused {
            self.keyboard.clear_game();
            self.gamepads.clear_kiu_game();
            self.sprint.reset();
            self.manual_aim_off = false;
            if self.keyboard.aiming() {
                self.set_mouse_aim(None);
            }
        } else if self.menus_blocking_game() {
            if self.keyboard.aiming() {
                self.set_mouse_aim(None);
            }
        } else if self.focused {
            // Always keep `self.keyboard.game_mode(said)` updated during KIU battle regardless
            // of whether a controller is active, so mouse/trackpad and controller work
            // seamlessly together on the exact same frame.
            if let Some(mode) = self.keyboard.game_mode(said) {
                match mode {
                    Some(aim_mode) => {
                        self.manual_aim_off = false;
                        // Stay courteous to pure-gamepad windowed users: don't force-grab the
                        // cursor on battle entry while a controller is active until the player
                        // moves/clicks the mouse or trackpad; if mouse aim is already engaged,
                        // keep it in sync across Air <-> Land transitions.
                        if !is_kiu || !self.gamepads.is_active() || self.keyboard.aiming() {
                            self.pick_aim(Some(aim_mode));
                        }
                    }
                    None => {
                        self.manual_aim_off = false;
                        if self.keyboard.aiming() {
                            self.pick_aim(None);
                        }
                    }
                }
            }
            // If the player returned to live battle (e.g. closed Settings via `X`, loaded a save
            // state, or unpaused) while keyboard/mouse is active, automatically re-engage & lock.
            if !self.keyboard.aiming()
                && !self.manual_aim_off
                && !self.paused
                && !self.gamepads.is_active()
                && !self.last_prompt_gamepad
                && self.keyboard.game_aim_mode().is_some()
            {
                self.maybe_engage_battle_mouse_aim();
            }
            // Windows periodic self-healing guard: if Windows OS, a screenshot tool, or an
            // overlay silently cleared `ClipCursor`, restore it promptly with zero overhead
            // when the clip rect already matches.
            #[cfg(target_os = "windows")]
            if self.keyboard.aiming()
                && !self.paused
                && (self.cursor_grab_pending
                    || self.last_grab_check.elapsed() >= Duration::from_millis(200))
            {
                self.reapply_cursor_grab();
            }
        }

        let win_size = self.window.as_ref().map(|w| w.inner_size());
        let preferred_top_w = self.preferred_top_width();
        let supports_merged = self.backend.as_ref().is_some_and(Backend::supports_merged_hubs);
        let in_mp_session = self.in_multiplayer_session();
        let mut post_paused = false;

        let outcome = {
            let Some(game) = &mut self.game else { return };
            // in play while the overrides say so, see IN_PLAY_QUIET
            let was_in_play = game.out_of_play <= IN_PLAY_QUIET;
            game.out_of_play = if said != 0 { 0 } else { game.out_of_play.saturating_add(1) };
            if said != 0 {
                game.flying = said == input::GAME_FLYING;
                game.game_mode = said;
            } else if game.out_of_play > IN_PLAY_QUIET || kiu_paused {
                game.game_mode = 0;
            }
            if self.last_hud_flying != Some(game.flying) {
                self.last_hud_flying = Some(game.flying);
                let mode = if game.flying {
                    settings::HudCombatMode::Air
                } else {
                    settings::HudCombatMode::Ground
                };
                let gpu_cfg = self.settings.hud.to_gpu_config(mode);
                zakuro_gpu::set_hud_config(gpu_cfg);
                zakuro_gpu::set_hud_scale(gpu_cfg.hud_scale);
            }
            if kiu_pre.is_some() {
                let offsets = game.system.services.fs.take_romfs_read_offsets();
                if let Some(stage) = game.chapter_index.detect_from_offsets(&offsets) {
                    game.detected_stage = Some(stage);
                } else if game.kiu.on_title
                    || matches!(
                        game.kiu.layout,
                        zakuro_gpu::ScreenLayout::FileSelect
                            | zakuro_gpu::ScreenLayout::NewFileProfile
                            | zakuro_gpu::ScreenLayout::ModeSelect
                            | zakuro_gpu::ScreenLayout::SoloHub
                            | zakuro_gpu::ScreenLayout::ChapterSelect
                    )
                {
                    game.detected_stage = None;
                }
            }
            if let Some(ptr) = game.kiu_sound_engine_ptr {
                sync_kiu_voice_volume(
                    &mut game.system.memory,
                    ptr,
                    self.settings.voice_volume,
                    &mut game.kiu_voice_vol_active,
                );
            }
            #[cfg(not(target_os = "horizon"))]
            if game.is_kiu {
                let save_events = game.system.services.fs.take_save_fs_events();
                let rl_connected = game.recomp_ach.is_active();
                self.menus.achievements.rl_connected = rl_connected;
                for event in save_events {
                    if let Some(update) =
                        game.kiu_save_tracker
                            .handle_event(event, game.frame, &game.recomp_ach)
                    {
                        if let Some((chapter, intensity)) = update.cleared_chapter {
                            let coins = zakuro_core::services::fs::play_coins_for_intensity(intensity);
                            if let Some((old_coins, new_coins)) =
                                zakuro_core::services::fs::award_play_coins(
                                    &game.system.services.fs.user_dir,
                                    coins,
                                )
                            {
                                log::info!(
                                    "kiu: awarded +{coins} Play Coin(s) for clearing Chapter {chapter} at Intensity {intensity:.1} ({old_coins} -> {new_coins})"
                                );
                            }
                        }
                        self.menus
                            .achievements
                            .store
                            .update_progress_from_snapshot(&update.snapshot);
                        for ev in update.unlocked_events {
                            if let Some((def, ranked)) =
                                self.menus.achievements.store.record_live_event(&ev)
                            {
                                self.menus.achievements.toasts.enqueue(
                                    def,
                                    ranked,
                                    self.settings.achievement_popups,
                                    rl_connected,
                                );
                            }
                            if ev.ends_with("_intensity_9")
                                && self.menus.achievements.store.all_25_intensity_9_unlocked()
                            {
                                if let Some((def, ranked)) = self
                                    .menus
                                    .achievements
                                    .store
                                    .record_live_event("all_chapters_9_0")
                                {
                                    game.recomp_ach.event("all_chapters_9_0", game.frame);
                                    self.menus.achievements.toasts.enqueue(
                                        def,
                                        ranked,
                                        self.settings.achievement_popups,
                                        rl_connected,
                                    );
                                }
                            }
                        }
                    }
                }
            }
            if kiu_pre.is_none() {
                let in_play = game.out_of_play <= IN_PLAY_QUIET;
                game.system.gpu.set_in_play_atomic(in_play);
                // the automatic layout shows the bottom screen over the top one in
                // menus, where the game is played on it
                if in_play != was_in_play && self.layout == Screens::Auto {
                    if let Some(backend) = &mut self.backend {
                        backend.set_layout(self.layout.screens_in(in_play));
                    }
                }
            }
            let menu_blocks_pad = (self.menus.menu_open
                || self.menus.settings_open
                || self.menus.options_open
                || self.menus.hud_editor_open
                || self.menus.changelog_open
                || self.menus.cheats_open
                || self.menus.multiplayer_open
                || self.menus.backend_trial.is_some())
                && self.menus.rebinding_pad.is_none();
            let suppress_select = self.kiu_mode && self.menus.rebinding_pad.is_none();
            let in_battle_controls = is_kiu
                && !kiu_paused
                && !menu_blocks_pad
                && game.replay.is_none()
                && game.out_of_play <= IN_PLAY_QUIET;
            let on_foot = in_battle_controls && game.game_mode == input::GAME_ON_FOOT;
            let want_flight_bindings = in_battle_controls && game.game_mode == input::GAME_FLYING;
            let air_barrel_roll = in_battle_controls
                && game.game_mode == input::GAME_FLYING
                && self.settings.air_manual_barrel_roll;
            let kb_sprint_dedicated = (on_foot && self.settings.sprint_mode.is_dedicated()) || air_barrel_roll;
            let pad_sprint_dedicated = (on_foot && self.settings.pad_sprint_mode.is_dedicated()) || air_barrel_roll;
            let in_dodge_battle = on_foot;
            // Ground <-> Flight bindings follow active combat mode (menus/lobby always use Ground).
            if want_flight_bindings != self.bindings_flying {
                self.bindings_flying = want_flight_bindings;
                self.live_keys = self.settings.live_keys(want_flight_bindings);
                self.live_pad = self.settings.live_pad(want_flight_bindings);
                self.keyboard.swap_keys(self.live_keys.clone());
                self.gamepads.set_buttons(self.live_pad.clone());
                self.prompts_stale = true;
            }
            self.keyboard.set_in_vehicle(in_battle_controls && game.game_mode == input::GAME_VEHICLE);
            self.keyboard.set_on_foot(on_foot);
            let post_fx_scene = if !is_kiu {
                zakuro_gpu::PostFxSceneMode::Showcase
            } else if matches!(
                game.kiu.layout,
                zakuro_gpu::ScreenLayout::FileSelect
                    | zakuro_gpu::ScreenLayout::NewFileProfile
                    | zakuro_gpu::ScreenLayout::ModeSelect
                    | zakuro_gpu::ScreenLayout::ChapterSelect
                    | zakuro_gpu::ScreenLayout::BottomOnly
            ) {
                zakuro_gpu::PostFxSceneMode::Menu2d
            } else if game.game_mode == input::GAME_FLYING && game.out_of_play <= IN_PLAY_QUIET {
                zakuro_gpu::PostFxSceneMode::AirBattle
            } else if matches!(game.game_mode, input::GAME_ON_FOOT | input::GAME_VEHICLE)
                && game.out_of_play <= IN_PLAY_QUIET
            {
                zakuro_gpu::PostFxSceneMode::LandBattle
            } else {
                zakuro_gpu::PostFxSceneMode::Showcase
            };
            zakuro_gpu::set_post_fx_scene_mode(post_fx_scene);
            self.keyboard.set_sprint_latched(self.sprint.is_toggled());
            self.gamepads.set_menu_dpad(is_kiu && !in_battle_controls);
            // the gyro points at the game's menus (not at this app's own windows)
            self.gyro_pointer_on = is_kiu
                && !in_battle_controls
                && !menu_blocks_pad
                && self.focused
                && game.replay.is_none()
                && self.settings.pad_gyro
                && self.settings.pad_gyro_menu_pointer;
            self.gamepads.set_menu_pointer(self.gyro_pointer_on);
            // Update gyro pointer after `gyro_pointer_on` is decided for this frame so entering
            // battle never steals a frame of battle gyro aim.
            let (gyro_touch, gyro_moved) = if !self.gyro_pointer_on {
                let was_visible = self.gyro_pointer.position().is_some();
                self.gyro_pointer.hide();
                self.gyro_pointer_tap_blocked = true;
                if was_visible {
                    self.menu_hover.clear();
                }
                (None, false)
            } else if let Some(size) = win_size {
                let was_visible = self.gyro_pointer.position().is_some();
                let eye_w = match self.settings.stereo().mode {
                    zakuro_gpu::StereoMode::SideBySide => (size.width / 2).max(1),
                    _ => size.width.max(1),
                };
                let eye_h = size.height.max(1);
                let delta = self.gamepads.take_gyro_delta();
                let (_, recenter) = self.gamepads.menu_pointer_buttons();
                let moved = self.gyro_pointer.update(
                    delta,
                    (eye_w as f32, eye_h as f32),
                    self.settings.pad_gyro_speed,
                    recenter,
                );
                if moved {
                    self.gamepad_hid_cursor = true;
                    if self.cursor_visible {
                        if let Some(window) = &self.window {
                            window.set_cursor_visible(false);
                        }
                        self.cursor_visible = false;
                    }
                }
                let pos = self.gyro_pointer.position();
                if !was_visible && pos.is_some() {
                    // Pointer just woke up: require a fresh ZR press before tapping so
                    // a trigger held beforehand never auto-clicks on wake.
                    self.gyro_pointer_tap_blocked = true;
                }
                if was_visible && pos.is_none() {
                    self.menu_hover.clear();
                    self.gyro_pointer_tap_blocked = true;
                }
                let touch = pos.and_then(|p| {
                    let screens = if self.layout == Screens::Auto {
                        self.layout.screens_in(game.out_of_play <= IN_PLAY_QUIET)
                    } else {
                        self.layout.screens()
                    };
                    let eff_w = kiu_common::effective_top_width(
                        preferred_top_w,
                        screens,
                        game.is_kiu && game.kiu.on_title,
                    );
                    if game.is_kiu && self.layout == Screens::Auto {
                        game.kiu.touch(eye_w, eye_h, eff_w, self.settings.integer_scale, p.0, p.1)
                    } else {
                        let (_, bottom) = layout(eye_w, eye_h, screens, eff_w, self.settings.integer_scale);
                        let bottom = bottom?;
                        let x = p.0 - bottom.x;
                        let y = p.1 - bottom.y;
                        (x >= 0.0 && y >= 0.0 && x < bottom.width && y < bottom.height).then(|| {
                            (
                                ((x / bottom.width) * 320.0).clamp(0.0, 319.0) as u16,
                                ((y / bottom.height) * 240.0).clamp(0.0, 239.0) as u16,
                            )
                        })
                    }
                });
                (touch, moved)
            } else {
                (None, false)
            };
            let kb_state = self.keyboard.state_for(kb_sprint_dedicated);
            let kb_moving = kb_state.circle_x.hypot(kb_state.circle_y) >= 0.2;
            let (plx, ply) = self.gamepads.left_stick(self.settings.pad_deadzone);
            let pad_moving = plx.hypot(ply) >= self.settings.pad_deadzone.max(0.15);
            let mut input = match &mut game.replay {
                Some(replay) => replay.input(game.frame),
                None if menu_blocks_pad || !self.focused => zakuro_core::services::hid::InputState::default(),
                None => self.gamepads.apply_filtered(
                    kb_state,
                    suppress_select,
                    pad_sprint_dedicated,
                    in_dodge_battle,
                    on_foot,
                ),
            };
            if kiu_pre.is_some_and(|pre| pre.on_title) && (!input.buttons.is_empty() || self.mouse_down) {
                input.buttons |= PadState::A;
            }
            game.frame += 1;
            if let Some(recorder) = &mut game.recorder {
                recorder.record(input);
            }
            // Simultaneous gamepad (right-stick + gyro) AND mouse/trackpad aiming for KIU:
            // both sources contribute to the same MLK1/MAM1 mailbox write on every battle frame.
            if is_kiu && game.replay.is_none() && kiu_pre.is_none_or(|pre| pre.in_battle) {
                // Consume the 3DS Circle Pad Pro C-stick in battle so KIU's
                // left-handed Circle Pad Pro handler never moves Pit on right-stick input,
                // while keeping right-stick C-stick free for Idol/Weapon orbit in menus.
                input.c_stick_x = 0.0;
                input.c_stick_y = 0.0;
            }
            let pad_contrib = if is_kiu && self.focused && !kiu_paused && !menu_blocks_pad && game.replay.is_none() {
                self.gamepads.take_kiu_aim_contribution(
                    said,
                    gamepad::PadAimSettings {
                        air_speed: self.settings.pad_air_speed,
                        land_speed: self.settings.pad_land_speed,
                        deadzone: self.settings.pad_deadzone,
                        invert_air_x: self.settings.pad_invert_air_x,
                        invert_air_y: self.settings.pad_invert_air_y,
                        invert_land_x: self.settings.pad_invert_land_x,
                        invert_land_y: self.settings.pad_invert_land_y,
                        gyro: self.settings.pad_gyro,
                        gyro_speed: self.settings.pad_gyro_speed,
                        sprint_mode: self.settings.pad_sprint_mode,
                        air_manual_barrel_roll: self.settings.air_manual_barrel_roll,
                        stick_camera_mode: self.settings.pad_stick_camera_mode,
                        gyro_camera_mode: self.settings.pad_gyro_camera_mode,
                    },
                    &mut input,
                )
            } else {
                // Drain any integrated gyro turns while paused, in menus, or unfocused so
                // resuming never snaps the camera with accumulated motion.
                self.gamepads.discard_gyro_delta();
                None
            };
            let kb_contrib = if self.focused && !menu_blocks_pad && game.replay.is_none() {
                self.keyboard.take_aim_contribution(
                    kb_sprint_dedicated,
                    self.settings.land_camera_mode,
                    self.settings.mouse_acceleration,
                )
            } else {
                None
            };
            let touch_out = if is_kiu && self.focused && !kiu_paused && !menu_blocks_pad && game.replay.is_none() {
                self.touch_overlay.apply_frame(
                    game.game_mode,
                    &touch_overlay::TouchAimSettings {
                        fire_while_aiming: self.settings.touch_fire_while_aiming,
                        air_speed: self.settings.air_aim_speed,
                        land_speed: self.settings.land_aim_speed,
                        invert_air_x: self.settings.invert_air_aim_x,
                        invert_air_y: self.settings.invert_air_aim_y,
                        invert_land_x: self.settings.invert_land_aim_x,
                        invert_land_y: self.settings.invert_land_aim_y,
                    },
                    &mut input,
                )
            } else {
                touch_overlay::TouchFrameOutput::default()
            };
            if touch_out.bottom_peek_pressed {
                game.toggle_bottom_pressed = true;
            }
            if touch_out.menu_pressed {
                self.menus.menu_open = true;
                self.keyboard.release();
                self.touch_overlay.reset();
            }
            let in_kiu_battle = is_kiu
                && !kiu_paused
                && (pad_contrib.is_some()
                    || kb_contrib.is_some()
                    || touch_out.aim.is_some()
                    || game.out_of_play <= IN_PLAY_QUIET
                    || kiu_pre.is_some_and(|pre| pre.in_battle));
            if is_kiu && (pad_contrib.is_some() || kb_contrib.is_some() || touch_out.aim.is_some()) {
                // R (Z-target / level camera) and Y (reticle center) are driven through the
                // host mailbox so native KIU button handlers do not fight them.
                input.buttons.remove(PadState::R | PadState::Y);
            }
            if in_kiu_battle && input.buttons.intersects(PadState::ZL | PadState::ZR) {
                // Promote ZL / ZR (alt fire) to L on both KB+M and controller throughout KIU
                // battle, even before mouse aim is grabbed or while a controller is idle.
                input.buttons.remove(PadState::ZL | PadState::ZR);
                input.buttons.insert(PadState::L);
            }
            let in_mp = self.room.is_some() || self.room_connecting.is_some();
            kiu_common::set_multiplayer_active(in_mp);
            let mut merged_aim = input::merge_aim_contributions(
                input::merge_aim_contributions(kb_contrib, pad_contrib),
                touch_out.aim,
            );
            if in_mp {
                merged_aim = input::strip_ztarget_for_multiplayer(merged_aim);
                input::clear_stale_ztarget_mailbox(&mut game.system.memory.host_mailbox);
            }
            input::write_aim_mailbox(
                &mut game.system.memory.host_mailbox,
                &mut self.aim_untaken,
                merged_aim,
            );
            let z_target_now = merged_aim.is_some_and(|c| {
                matches!(c.mark, input::MOUSE_LOOK_RECENTER | input::MOUSE_LOOK_HOLD)
            });
            zakuro_gpu::set_post_fx_z_target(z_target_now);
            let kb_sprint_pressed = self.keyboard.take_sprint_press();
            let kb_dodge_pressed = self.keyboard.take_dodge_press();
            let (active_sprint_mode, sprint_button_held) = resolve_active_sprint(
                self.settings.sprint_mode,
                self.settings.pad_sprint_mode,
                kb_moving,
                pad_moving,
                self.keyboard.sprint_held() || kb_sprint_pressed,
                self.gamepads.sprint_held(),
                &mut self.last_move_source,
            );
            let touch_sprint_input = match active_sprint_mode {
                settings::SprintMode::ToggleButton => {
                    // In Toggle mode, only the dedicated Sprint touch pill flips Sprint <-> Walk
                    // so pushing the virtual stick forward never spam-toggles Sprint.
                    touch_out.sprint_pill_held
                }
                settings::SprintMode::HoldButton => {
                    touch_out.sprint_pill_held || touch_out.stick_radial_sprint
                }
                settings::SprintMode::Classic => touch_out.sprint_pill_held || touch_out.stick_radial_sprint,
            };
            let active_sprint_mode = if touch_sprint_input && !active_sprint_mode.is_dedicated() {
                settings::SprintMode::HoldButton
            } else {
                active_sprint_mode
            };
            let sprint_button_held = sprint_button_held || touch_sprint_input;
            let moving = input.circle_x.hypot(input.circle_y) >= 0.2;
            if air_barrel_roll {
                let air_dodge_held =
                    self.keyboard.sprint_held() || self.gamepads.sprint_held() || touch_out.sprint_pill_held;
                self.sprint.step_air_barrel_roll(
                    true,
                    air_dodge_held,
                    kb_sprint_pressed,
                    &mut game.system.memory.host_mailbox[kiu_common::MAILBOX_SPRINT_WORD],
                );
            } else if let Some(latched) = self.sprint.step(
                active_sprint_mode,
                on_foot,
                sprint_button_held,
                moving,
                &mut game.system.memory.host_mailbox[kiu_common::MAILBOX_SPRINT_WORD],
            ) {
                let msg = if latched {
                    "Movement: Always Sprint"
                } else {
                    "Movement: Walk"
                };
                self.menus.toast = Some((msg.to_owned(), Instant::now()));
            }
            let tap_dodge_held = self.keyboard.dodge_held() || self.gamepads.dodge_held();
            self.sprint.step_tap_dodge(
                on_foot,
                tap_dodge_held,
                kb_dodge_pressed,
                &mut game.system.memory.host_mailbox[kiu_common::MAILBOX_SPRINT_WORD],
            );
            if input.touch.is_none()
                && !menu_blocks_pad
                && self.android_secondary_active == Some(Screen::Bottom)
            {
                input.touch = android_bridge::secondary_touch();
            }
            if game.is_kiu && !menu_blocks_pad && game.kiu.how_to_play.is_some() {
                if input.buttons.intersects(PadState::START | PadState::B) {
                    game.kiu.request_how_to_play_skip();
                }
                if game.kiu.poll_how_to_play_skip_start() {
                    input.buttons.insert(PadState::START);
                }
            }
            if is_kiu {
                if in_kiu_battle
                    || self.keyboard.aiming()
                    || menu_blocks_pad
                    || self.touch_overlay.is_visible()
                {
                    self.keyboard.clear_menu_wheel();
                    self.menu_hover.clear();
                    game.system.memory.host_mailbox[kiu_common::MAILBOX_MENU_HOVER_WORD] = 0;
                } else if self.gyro_pointer.position().is_some() && self.gyro_pointer_on {
                    // the gyro pointer always hovers (no select-then-confirm), and its tap
                    // button touches where it points, held to drag (armed only after release
                    // across pointer wake / menu transitions so a held trigger never auto-taps).
                    let (raw_tap, _) = self.gamepads.menu_pointer_buttons();
                    if !raw_tap {
                        self.gyro_pointer_tap_blocked = false;
                    }
                    let tap = raw_tap && !self.gyro_pointer_tap_blocked;
                    if input
                        .buttons
                        .intersects(PadState::UP | PadState::DOWN | PadState::LEFT | PadState::RIGHT)
                        || input.circle_x.abs() > 0.35
                        || input.circle_y.abs() > 0.35
                    {
                        // button navigation takes over until the controller points again
                        self.gyro_pointer.hide();
                        self.gyro_pointer_tap_blocked = true;
                        self.menu_hover.on_non_mouse_nav();
                        game.system.memory.host_mailbox[kiu_common::MAILBOX_MENU_HOVER_WORD] = 0;
                    } else {
                        if gyro_moved {
                            self.menu_hover.on_pointer_move(gyro_touch);
                        }
                        if tap && gyro_touch.is_some() {
                            input.touch = gyro_touch;
                        }
                        let eligible = self.focused
                            && !self.paused
                            && !game.kiu.pause_hidden
                            && !game.kiu.unified_hidden;
                        let frontend_safe =
                            kiu_common::menu_hover_frontend_safe(game.kiu.layout, game.kiu.on_title);
                        game.system.memory.host_mailbox[kiu_common::MAILBOX_MENU_HOVER_WORD] =
                            self.menu_hover.mailbox_word(eligible, tap, frontend_safe);
                    }
                } else if !self.settings.menu_mouse_hover {
                    self.menu_hover.clear();
                    game.system.memory.host_mailbox[kiu_common::MAILBOX_MENU_HOVER_WORD] = 0;
                } else {
                    // Keyboard / gamepad directional nav suppresses stationary mouse hover
                    // until the user physically moves the pointer again.
                    if input
                        .buttons
                        .intersects(PadState::UP | PadState::DOWN | PadState::LEFT | PadState::RIGHT)
                        || input.circle_x.abs() > 0.35
                        || input.circle_y.abs() > 0.35
                    {
                        self.menu_hover.on_non_mouse_nav();
                    }
                    let eligible = self.cursor_inside
                        && self.focused
                        && !self.paused
                        && !game.kiu.pause_hidden
                        && !game.kiu.unified_hidden;
                    // Never inject synthetic `OnClick(0x01)` (`fn_menu_dispatch_down`) on
                    // frontend 3D menus for PC mouse hover: KIU's frontend buttons (already-
                    // focused two-tap items, single-click controls, and weapon list rows)
                    // confirm/activate immediately on `OnClick`, causing accidental auto-clicks
                    // when moving the cursor. Keep Pause & Dialog highlight-only hover intact.
                    let frontend_safe = false;
                    let clicking = self.mouse_down || input.touch.is_some();
                    game.system.memory.host_mailbox[kiu_common::MAILBOX_MENU_HOVER_WORD] =
                        self.menu_hover.mailbox_word(eligible, clicking, frontend_safe);
                }
            }
            self.keyboard.frame_done();
            if let Some((bx, by, ref mut unpause_delay, ref mut hold_frames)) = self.practice_touch_pulse {
                if *unpause_delay > 0 {
                    if *unpause_delay >= 29 {
                        input.buttons.insert(PadState::START);
                    } else if *unpause_delay > 6
                        && game.kiu.layout == zakuro_gpu::ScreenLayout::Together
                        && game.kiu.together_sub == kiu_common::TOGETHER_SUB_PRACTICE
                    {
                        *unpause_delay = 6;
                    }
                    *unpause_delay -= 1;
                    input.touch = None;
                } else if *hold_frames > 0 {
                    input.touch = Some((bx, by));
                    *hold_frames -= 1;
                } else {
                    self.practice_touch_pulse = None;
                }
            }
            let trimmed_nick = self.settings.nickname.trim();
            let live_username = if trimmed_nick.is_empty() {
                "Player"
            } else {
                trimmed_nick
            };
            if !game
                .system
                .config
                .username
                .chars()
                .eq(live_username.chars().take(10))
            {
                game.system.config.username = live_username.chars().take(10).collect();
            }
            if is_kiu {
                game.kiu
                    .sync_multiplayer_nickname(&mut game.system.memory, &self.settings.nickname);
                let in_together = in_mp_session
                    || game.system.services.uds.is_initialized()
                    || kiu_common::is_online_manager_active(&mut game.system.memory)
                    || kiu_common::read_guest_together_state(&mut game.system.memory).is_some();
                let wanted = self.settings.native_60fps
                    && self.settings.fps_limit != FpsLimit::Fps30
                    && !in_together
                    && game.kiu.how_to_play.is_none();
                kiu_common::set_together_active(in_together);
                let y2r_movie = game.system.services.y2r.is_movie_active();
                let guest_movie = kiu_common::read_guest_movie_active(&mut game.system.memory);
                let title_sizzle = game
                    .system
                    .gpu
                    .flags()
                    .on_title_sizzle
                    .load(std::sync::atomic::Ordering::Relaxed);
                kiu_common::set_movie_active(y2r_movie);
                if let Some(backend) = &mut self.backend {
                    static FMV_UPSCALE_ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                    let fmv_allowed = *FMV_UPSCALE_ENABLED.get_or_init(|| {
                        std::env::var("ZAKURO_FMV_UPSCALE")
                            .ok()
                            .map_or(true, |v| !matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "false" | "off" | "no"))
                    });
                    let res_scale = self
                        .options
                        .resolution
                        .unwrap_or(self.settings.resolution)
                        .clamp(1, zakuro_gpu::MAX_SCALE);
                    let fmv_active = y2r_movie || guest_movie || title_sizzle || game.kiu.how_to_play.is_some();
                    let fmv_scale = if fmv_allowed && fmv_active && res_scale > 1 {
                        res_scale.min(6) as u8
                    } else {
                        0
                    };
                    if fmv_scale != self.fmv_upscale_active {
                        self.fmv_upscale_active = fmv_scale;
                        log::info!(
                            "kiu: FMV upscaler -> {}x (res={res_scale}x, y2r={y2r_movie}, moflex={guest_movie}, sizzle={title_sizzle})",
                            fmv_scale
                        );
                    }
                    backend.set_fmv_upscale(fmv_scale);
                }
                kiu_common::set_native_60fps_wanted(wanted);
            }
            game.system.set_input(input);
            let interpreted = |system: &System| system.interpreted_instructions + system.recompiled.as_ref().map_or(0, |library| library.fallbacks());
            let before = interpreted(&game.system);
            let faults = warm::page_faults();
            let barrier_before: u64 = zakuro_gpu::stats::BARRIER_NS
                .iter()
                .map(|c| c.load(std::sync::atomic::Ordering::Relaxed))
                .sum();
            let detailed_timers = self.settings.show_fps;
            zakuro_gpu::stats::set_timing_enabled(detailed_timers);
            let started = Instant::now();
            let outcome = game.system.run_frame();
            if is_kiu {
                game.kiu
                    .sync_multiplayer_nickname(&mut game.system.memory, &self.settings.nickname);
            }
            let now_native_60 = game.is_kiu && kiu_common::native_60fps_active();
            if now_native_60 != game.prev_native_60fps_active {
                game.prev_native_60fps_active = now_native_60;
                log::info!(
                    "kiu: native 60 FPS -> {}",
                    if now_native_60 { "active" } else { "inactive" }
                );
                game.system.reset_interpolation();
                game.system.clear_replay_showing();
                self.last_replay_rendered = None;
                self.replay_epoch = game.system.replay_epoch();
                self.replay_start = Instant::now();
                self.last_coupled_present = None;
            }
            // a frame far over its 16.7 ms is a hitch the player feels; the log
            // around it says what the game was doing
            let took = started.elapsed();
            let gpu = zakuro_gpu::stats::take();
            let barrier_after: u64 = zakuro_gpu::stats::BARRIER_NS
                .iter()
                .map(|c| c.load(std::sync::atomic::Ordering::Relaxed))
                .sum();
            let barrier_ms = barrier_after.saturating_sub(barrier_before) as f64 / 1e6;
            // and the whole time since the last frame, showing it included, which
            // catches a stall outside the emulation too; a pause or the menu is no hitch
            let since = self.last_emulated.replace(started).map(|last| started - last).unwrap_or_default();
            let menu = self.paused || self.menus.menu_open;
            if !menu {
                let target_ns = if self.settings.fps_limit == settings::FpsLimit::Fps30 {
                    33_333_333
                } else {
                    16_666_667
                };
                android_bridge::adpf_report_frame(
                    game.system.gpu.worker_tid(),
                    took.as_nanos().min(i64::MAX as u128) as i64,
                    target_ns,
                );
            }
            if !menu && (took.as_millis() >= 50 || since.as_millis() >= 100) {
                if detailed_timers {
                    log::warn!(
                        "hitch: frame {} took {:.0} ms, {:.0} ms since the last, {} instructions interpreted, \
                         {} draws in {:.0} ms: vertices {:.0} ms, textures {:.0} ms, waiting for the GPU {:.0} ms; \
                         gpu thread wait {:.0} ms, recompiled code {:.0} ms, services {:.0} ms, frame end {:.0} ms, \
                         sound {:.0} ms, {} syncs with the GPU in {:.0} ms, {} pages brought in",
                        game.frame,
                        took.as_secs_f64() * 1000.0,
                        since.as_secs_f64() * 1000.0,
                        interpreted(&game.system) - before,
                        gpu.draws,
                        gpu.drawing,
                        gpu.shading,
                        gpu.textures,
                        gpu.waiting,
                        barrier_ms,
                        gpu.recompiled,
                        gpu.services,
                        gpu.frame_end,
                        gpu.audio,
                        gpu.syncs,
                        gpu.sync,
                        warm::page_faults() - faults
                    );
                } else {
                    log::warn!(
                        "hitch: frame {} took {:.0} ms, {:.0} ms since the last, {} instructions interpreted, \
                         {} draws (enable Show FPS for per-phase breakdown), gpu thread wait {:.0} ms, \
                         recompiled code {:.0} ms, {} pages brought in",
                        game.frame,
                        took.as_secs_f64() * 1000.0,
                        since.as_secs_f64() * 1000.0,
                        interpreted(&game.system) - before,
                        gpu.draws,
                        barrier_ms,
                        gpu.recompiled,
                        warm::page_faults() - faults
                    );
                }
            }
            if let Some(pre) = kiu_pre {
                let cur_screens = if self.layout == Screens::Auto {
                    game.kiu.layout
                } else {
                    self.layout.screens_in(game.out_of_play <= IN_PLAY_QUIET)
                };
                let pref_top_w = match win_size {
                    Some(size) => self.settings.top_shape.width_for_viewport(size.width, size.height),
                    None => self.settings.top_shape.width(),
                };
                let cauldron_top_w = kiu_common::effective_top_width(
                    pref_top_w,
                    cur_screens,
                    game.kiu.on_title,
                );
                let touching_slider = self.mouse_down
                    && !self.menus.menu_open
                    && win_size.is_some_and(|size| {
                        kiu_common::is_touching_cauldron_slider(
                            size.width,
                            size.height,
                            cauldron_top_w,
                            self.settings.integer_scale,
                            self.cursor.0,
                            self.cursor.1,
                        )
                    });
                if pre.needs_frontend_gpu_sync(
                    game.kiu.layout,
                    game.kiu.together_sub,
                    &mut game.system.memory,
                ) {
                    // Drain Frame N's GPU queue before `post_frame()` so 16:9 menu presenters
                    // receive the exact layout and sub-state rasterized into Frame N.
                    game.system.gpu.wait_idle();
                }
                let flags = game.system.gpu.flags();
                let post = game.kiu.post_frame(
                    &flags,
                    &mut game.system.memory,
                    pre,
                    touching_slider,
                    supports_merged,
                );
                post_paused = post.on_pause;
                if post.reset_interpolation {
                    game.system.reset_interpolation();
                }
                let eff_width = kiu_common::effective_top_width(
                    pref_top_w,
                    post.layout,
                    game.kiu.on_title,
                );
                let eff_aspect = eff_width / 240.0;
                zakuro_gpu::set_top_aspect(eff_aspect);
                kiu_common::set_target_aspect(eff_aspect);
                if let Some(backend) = &mut self.backend {
                    backend.set_top_width(eff_width);
                    if let Some(sub) = post.pause_state {
                        backend.set_pause_state(sub);
                    }
                    if let Some(sub) = post.profile_state {
                        backend.set_profile_state(sub);
                    }
                    if let Some(sub) = post.unified_state {
                        backend.set_unified_state(sub);
                    }
                    backend.set_file_modal(post.file_modal);
                    if let Some(title_r) = post.chapter_title_right {
                        backend.set_chapter_state(title_r);
                        backend.set_chapter_palutena(post.chapter_palutena);
                    }
                    if let Some(sub) = post.weapon_state {
                        backend.set_weapon_state(sub);
                    }
                    if let Some((cx, opacity, hud_flags)) = post.cauldron_state {
                        backend.set_cauldron_state(cx, opacity, hud_flags);
                    }
                    if let Some((sub, flags)) = post.together_state {
                        backend.set_together_state(sub, flags);
                    }
                    if post.layout_changed {
                        let target_layout = match self.android_secondary_active {
                            Some(Screen::Bottom) => zakuro_gpu::ScreenLayout::TopOnly,
                            Some(Screen::Top) => zakuro_gpu::ScreenLayout::BottomOnly,
                            None => post.layout,
                        };
                        log::info!("kiu: layout -> {:?} at frame {}", target_layout, game.frame);
                        backend.set_layout(target_layout);
                    }
                }
                if post.layout_changed {
                    // Entering a new menu screen must never immediately fire a held gyro-pointer
                    // tap or inject a stationary hover event until the user moves again.
                    self.touch_drag_captured = false;
                    self.gyro_pointer_tap_blocked = true;
                    self.menu_hover.on_non_mouse_nav();
                    kiu_common::aot_overrides::reset_menu_hover_override_state();
                }
                // Allow both TopOnly and LargeTop during active battle so toggling the
                // bottom screen (F2) or playing sections/practice with bottom-screen UI
                // never drops interpolation back to 30 fps. Also give `out_of_play`
                // ~8 refreshes (~133 ms) of hysteresis so a single [3, 1] cadence slip
                // never resets interpolation into a 6-refresh warmup dead zone.
                let mp_throttled = self.room.is_some() && self.interp_load_guard.is_throttled(Instant::now());
                let interp_allowed = wants_gpu_interpolation(
                    self.settings.frame_interpolation,
                    self.settings.fps_limit,
                    now_native_60,
                ) && !mp_throttled;
                let effective_smooth = interp_allowed
                    && pre.res_battle
                    && game.kiu.out_of_play <= 8
                    && !post.on_pause
                    && (matches!(
                        post.layout,
                        zakuro_gpu::ScreenLayout::TopOnly | zakuro_gpu::ScreenLayout::LargeTop
                    ) || (post.layout == zakuro_gpu::ScreenLayout::Together
                        && matches!(
                            game.kiu.together_sub,
                            kiu_common::TOGETHER_SUB_PRACTICE | kiu_common::TOGETHER_SUB_MATCH_HUD
                        )));
                if game.system.gpu.interpolating() != effective_smooth {
                    game.system.set_interpolation(effective_smooth);
                }
                game.system.set_interpolation_replay(effective_smooth && self.settings.fps_limit.is_high_fps());
            } else if game.is_kiu {
                // Manual screen layout (non-Auto) on KIU honors the user's frame
                // interpolation setting whenever battle aim overrides report active gameplay.
                let mp_throttled = self.room.is_some() && self.interp_load_guard.is_throttled(Instant::now());
                let effective_smooth = wants_gpu_interpolation(
                    self.settings.frame_interpolation,
                    self.settings.fps_limit,
                    now_native_60,
                ) && !mp_throttled
                    && game.out_of_play <= IN_PLAY_QUIET;
                if game.system.gpu.interpolating() != effective_smooth {
                    game.system.set_interpolation(effective_smooth);
                }
                game.system.set_interpolation_replay(effective_smooth && self.settings.fps_limit.is_high_fps());
            }
            game.count_frame();
            let sound = game.system.take_audio();
            // fast forward plays no sound, there is too much of it too soon
            if let (Some(audio), false) = (&self.audio, self.fast_forwarding) {
                audio.push(&sound);
            }
            outcome
        };

        if post_paused {
            self.keyboard.clear_game();
            if self.keyboard.aiming() {
                self.set_mouse_aim(None);
            }
        }

        match outcome {
            FrameOutcome::Completed => {}
            FrameOutcome::Exited => {
                log::info!("the title exited");
                self.back_to_library();
            }
            FrameOutcome::Faulted => {
                log::error!("the title stopped on a fault");
                if let Some(game) = &self.game {
                    let errors = game.system.fatal_errors.join("; ");
                    if !errors.is_empty() {
                        log::error!("{errors}");
                    }
                    let message = format!("The game stopped on a fault. {errors}");
                    self.menus.report = Some((message.clone(), report::text(&game.name, &game.system)));
                    self.menus.message = Some(message);
                }
                self.back_to_library();
            }
        }
    }

    /// the name the player goes by, the console's too.
    fn nickname(&self) -> String {
        match self.settings.nickname.trim() {
            "" => "Player".into(),
            name => name.chars().take(10).collect(),
        }
    }

    /// gives the running game the room the player is in, and tells the room
    /// the game.
    fn link_room(&mut self) {
        let Some(game) = &mut self.game else { return };
        game.system.room = self.room.as_ref().map(|room| room.link()).or_else(|| {
            self.settings
                .local_wireless
                .then(zakuro_core::room::Link::local_only)
        });
        zakuro_core::services::uds::sync_shared_page_mac(&mut game.system);
        if let Some(room) = &self.room {
            let title_id = game.system.title.as_ref().map_or(0, |t| t.program_id());
            room.playing(&game.name, title_id);
        }
    }

    /// opens a LAN TCP room on the port chosen, starts UDP discovery, and joins it.
    fn host_room(&mut self) {
        let name = match self.settings.room_name.trim() {
            "" => format!("{}'s room", self.nickname()),
            name => name.to_owned(),
        };
        let port = self.settings.room_port;
        let nickname = self.nickname();
        let password = self.menus.room_password.clone();
        let game_name = self.game.as_ref().map_or_else(String::new, |g| g.name.clone());
        let has_password = !password.is_empty();
        self.start_room_task("Opening LAN room...", has_password, move || {
            let server = zakuro_core::room::Server::start(port, &name, &password, 16)
                .map_err(|error| format!("The room could not be opened on port {port}, {error}"))?;
            let actual_port = server.port();
            let address = format!("127.0.0.1:{actual_port}");
            let conn = zakuro_core::room::Connection::join(&address, &nickname, &password)?;
            let advertiser = lan_discovery::LanAdvertiser::start(lan_discovery::LanBeacon {
                magic: lan_discovery::LAN_MAGIC.to_owned(),
                nonce: lan_discovery::new_lan_nonce(),
                room_name: name,
                host_nickname: nickname,
                tcp_port: actual_port,
                player_count: 1,
                max_players: 16,
                has_password: !password.is_empty(),
                game_name,
                protocol_version: zakuro_core::room::PROTOCOL_VERSION,
            });
            Ok(ActiveRoom::Direct {
                conn,
                lan: Some(advertiser),
                server: Some(server),
            })
        });
    }

    /// Hosts a private invite-code room:
    /// - `p2p_hide_ip == true`: Unlisted IP-protected Cloudflare Durable Object room (full 6P speed, zero IP exposure).
    /// - `p2p_hide_ip == false`: Direct hole-punched Iroh QUIC P2P room (lowest ping for trusted friends).
    fn host_p2p_room(&mut self) {
        let name = match self.settings.room_name.trim() {
            "" => format!("{}'s room", self.nickname()),
            name => name.to_owned(),
        };
        let nickname = self.nickname();
        let password = self.menus.room_password.clone();
        let has_password = !password.is_empty();
        if self.settings.p2p_hide_ip {
            let base_url = self.settings.public_room_server_url.clone();
            self.start_room_task("Creating IP-hidden private room...", has_password, move || {
                let conn = ws_room::WsRoomConnection::create_and_join_unlisted(
                    &base_url, &name, &nickname, &password, 6,
                )?;
                Ok(ActiveRoom::PublicWs(conn))
            });
            return;
        }
        self.start_room_task("Starting P2P room & invite code...", has_password, move || {
            let host = p2p::P2pHost::start_with_privacy(
                &name,
                &password,
                &nickname,
                16,
                p2p::P2pPrivacyMode::Hybrid,
            )?;
            Ok(ActiveRoom::P2pHost(host))
        });
    }

    /// Joins a private invite-code room (auto-detects unlisted Cloudflare relay codes vs. Iroh P2P tickets).
    fn join_p2p_room(&mut self, invite_code: &str, password: &str) {
        let invite_code = invite_code.trim().to_owned();
        if invite_code.is_empty() {
            return;
        }
        let nickname = self.nickname();
        let password = password.to_owned();
        let has_password = !password.is_empty();
        if ws_room::parse_invite_code(&invite_code).is_some() {
            let base_url = self.settings.public_room_server_url.clone();
            self.start_room_task("Joining IP-hidden private room...", has_password, move || {
                let conn = ws_room::WsRoomConnection::join_invite(
                    &base_url,
                    &invite_code,
                    &nickname,
                    &password,
                )?;
                Ok(ActiveRoom::PublicWs(conn))
            });
            return;
        }
        let privacy = if self.settings.p2p_hide_ip {
            p2p::P2pPrivacyMode::RelayOnly
        } else {
            p2p::P2pPrivacyMode::Hybrid
        };
        let client_key = self.p2p_client_key.clone();
        self.start_room_task("Connecting over P2P...", has_password, move || {
            let conn = p2p::P2pConnection::join_with_privacy_and_key(
                &invite_code,
                &nickname,
                &password,
                privacy,
                Some(client_key),
            )?;
            Ok(ActiveRoom::P2pClient(conn))
        });
    }

    /// Creates and joins an IP-protected Public Room hosted on Cloudflare Durable Objects.
    fn host_ws_public_room(
        &mut self,
        name: &str,
        description: &str,
        region: ws_room::RoomRegion,
        max_players: usize,
        password: &str,
    ) {
        let base_url = self.settings.public_room_server_url.clone();
        let nickname = self.nickname();
        let room_name = match name.trim() {
            "" => format!("{nickname}'s Room"),
            s => s.to_owned(),
        };
        let req = ws_room::CreateWsRoomRequest {
            name: room_name,
            description: description.trim().to_owned(),
            region: region.code().to_owned(),
            max_players: max_players.clamp(2, 6),
            password: password.to_owned(),
            host_nickname: nickname.clone(),
            unlisted: false,
        };
        let pass = password.to_owned();
        let has_password = !pass.is_empty();
        self.start_room_task("Creating IP-protected public room...", has_password, move || {
            let conn = ws_room::WsRoomConnection::create_and_join(&base_url, req, &nickname, &pass)?;
            Ok(ActiveRoom::PublicWs(conn))
        });
    }

    /// Joins an existing IP-protected Public Room on Cloudflare Durable Objects by ID.
    fn join_ws_public_room(&mut self, room_id: &str, password: &str) {
        let base_url = self.settings.public_room_server_url.clone();
        let room_id = room_id.trim().to_owned();
        if room_id.is_empty() {
            return;
        }
        let nickname = self.nickname();
        let pass = password.to_owned();
        let has_password = !pass.is_empty();
        self.start_room_task("Joining IP-protected public room...", has_password, move || {
            let conn = ws_room::WsRoomConnection::join(&base_url, &room_id, &nickname, &pass)?;
            Ok(ActiveRoom::PublicWs(conn))
        });
    }

    /// Starts an asynchronous fetch of IP-protected Cloudflare Durable Object public rooms.
    fn refresh_ws_public_rooms(&mut self) {
        let url = self.settings.public_room_server_url.clone();
        self.menus.mp_ui.ws_rooms_loading = true;
        self.menus.mp_ui.ws_rooms_error = None;
        self.menus.mp_ui.ws_rooms_fetched = true;
        let (tx, rx) = std::sync::mpsc::channel();
        self.ws_public_rooms_rx = Some(rx);
        if std::thread::Builder::new()
            .name("ws public rooms".into())
            .spawn(move || {
                let _ = tx.send(ws_room::fetch_public_rooms(&url));
            })
            .is_err()
        {
            self.ws_public_rooms_rx = None;
            self.menus.mp_ui.ws_rooms_loading = false;
            self.menus.mp_ui.ws_rooms_error =
                Some("Could not start public room request thread.".into());
        }
    }

    /// Polls any pending Cloudflare Durable Object public room directory fetch.
    fn poll_ws_public_rooms(&mut self) {
        let Some(rx) = &self.ws_public_rooms_rx else { return };
        match rx.try_recv() {
            Ok(Ok(rooms)) => {
                self.ws_public_rooms_rx = None;
                self.menus.mp_ui.ws_rooms_loading = false;
                self.menus.mp_ui.ws_rooms_error = None;
                self.menus.mp_ui.ws_rooms = rooms;
            }
            Ok(Err(err)) => {
                self.ws_public_rooms_rx = None;
                self.menus.mp_ui.ws_rooms_loading = false;
                self.menus.mp_ui.ws_rooms_error = Some(err);
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.ws_public_rooms_rx = None;
                self.menus.mp_ui.ws_rooms_loading = false;
                self.menus.mp_ui.ws_rooms_error =
                    Some("Public rooms fetch stopped unexpectedly.".into());
            }
        }
    }

    /// joins the direct/LAN TCP room at `address` (`host:port`).
    fn join_room(&mut self, address: &str) {
        let address = address.trim().to_owned();
        if address.is_empty() {
            return;
        }
        let nickname = self.nickname();
        let password = self.menus.room_password.clone();
        let has_password = !password.is_empty();
        self.start_room_task("Connecting to room...", has_password, move || {
            let conn = zakuro_core::room::Connection::join(&address, &nickname, &password)?;
            Ok(ActiveRoom::Direct {
                conn,
                lan: None,
                server: None,
            })
        });
    }

    /// Joins a Citra/Azahar ENet UDP room at `address` (`host:port` or `host`).
    fn join_citra_room(&mut self, address: &str, password: &str) {
        let address = address.trim().to_owned();
        if address.is_empty() {
            return;
        }
        let nickname = self.nickname();
        let password = password.to_owned();
        let has_password = !password.is_empty();
        let console_id = self.settings.console_id;
        let initial_game = match &self.game {
            Some(g) => (
                g.name.clone(),
                g.system.title.as_ref().map_or(0, |t| t.program_id()),
            ),
            None => (String::new(), 0),
        };
        let label = format!("Joining Azahar room {address}...");
        self.start_room_task(&label, has_password, move || {
            let conn = citra_room::CitraRoomConnection::join(
                &address,
                &nickname,
                &password,
                console_id,
                (&initial_game.0, initial_game.1),
            )?;
            Ok(ActiveRoom::Citra { conn, address })
        });
    }

    /// Starts an asynchronous fetch of the Citra/Azahar public room directory.
    fn refresh_public_rooms(&mut self) {
        let url = self.settings.lobby_api_url.clone();
        self.menus.mp_ui.public_rooms_loading = true;
        self.menus.mp_ui.public_rooms_error = None;
        self.menus.mp_ui.public_rooms_fetched = true;
        let (tx, rx) = std::sync::mpsc::channel();
        self.public_rooms_rx = Some(rx);
        if std::thread::Builder::new()
            .name("lobby directory".into())
            .spawn(move || {
                let _ = tx.send(lobby_directory::fetch_public_rooms(&url));
            })
            .is_err()
        {
            self.public_rooms_rx = None;
            self.menus.mp_ui.public_rooms_loading = false;
            self.menus.mp_ui.public_rooms_error =
                Some("Could not start lobby directory request thread.".into());
        }
    }

    /// Polls any pending public room directory fetch without blocking UI/emulation.
    fn poll_public_rooms(&mut self) {
        let Some(rx) = &self.public_rooms_rx else { return };
        match rx.try_recv() {
            Ok(Ok(rooms)) => {
                self.public_rooms_rx = None;
                self.menus.mp_ui.public_rooms_loading = false;
                self.menus.mp_ui.public_rooms_error = None;
                self.menus.mp_ui.public_rooms = rooms;
            }
            Ok(Err(err)) => {
                self.public_rooms_rx = None;
                self.menus.mp_ui.public_rooms_loading = false;
                self.menus.mp_ui.public_rooms_error = Some(err);
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.public_rooms_rx = None;
                self.menus.mp_ui.public_rooms_loading = false;
                self.menus.mp_ui.public_rooms_error =
                    Some("Public lobby fetch stopped unexpectedly.".into());
            }
        }
    }

    /// Tears down any previous room and launches a background host/join task.
    fn start_room_task<F>(&mut self, status_label: &str, has_password: bool, f: F)
    where
        F: FnOnce() -> Result<ActiveRoom, String> + Send + 'static,
    {
        self.leave_room();
        self.room_has_password = has_password;
        self.menus.cheats_open = false;
        kiu_common::set_multiplayer_active(true);
        self.menus.mp_ui.connecting_label = status_label.to_owned();
        let (tx, rx) = std::sync::mpsc::channel();
        self.room_connecting = Some(rx);
        if std::thread::Builder::new()
            .name("room connect".into())
            .spawn(move || {
                let _ = tx.send(f());
            })
            .is_err()
        {
            self.room_connecting = None;
            kiu_common::set_multiplayer_active(false);
            self.menus.message = Some("Could not start connecting to the room.".into());
        }
    }

    /// polls a pending background room host/join task without blocking UI/audio.
    fn poll_room_connect(&mut self) {
        let Some(rx) = &self.room_connecting else { return };
        match rx.try_recv() {
            Ok(Ok(room)) => {
                self.room_connecting = None;
                let nonce = room.lan_nonce();
                self.room = Some(room);
                kiu_common::set_multiplayer_active(true);
                if let Some(browser) = &self.lan_browser {
                    browser.update_local_nonce(nonce);
                }
                self.link_room();
            }
            Ok(Err(error)) => {
                log::warn!("multiplayer: connection failed: {error}");
                self.room_connecting = None;
                kiu_common::set_multiplayer_active(false);
                self.menus.message = Some(format!("Multiplayer connection failed: {error}"));
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.room_connecting = None;
                kiu_common::set_multiplayer_active(false);
                self.menus.message = Some("Could not join the room, connection ended unexpectedly.".into());
            }
        }
    }

    /// leaves the room, and closes it when it is this program's.
    fn leave_room(&mut self) {
        if let Some(game) = &mut self.game {
            zakuro_core::services::uds::disconnect_room(&mut game.system);
            game.system.room = None;
        }
        self.room_connecting = None;
        self.room_has_password = false;
        self.dlp_guest = None;
        self.room = None;
        kiu_common::set_multiplayer_active(false);
        if let Some(browser) = &self.lan_browser {
            browser.update_local_nonce(None);
        }
        self.link_room();
    }

    /// Download Play as a guest: hears the offers in the room while no game
    /// runs, and starts the child once the host's game begins.
    fn download_play(&mut self) {
        let Some(room) = self.room.as_ref().filter(|_| self.game.is_none()) else {
            self.dlp_guest = None;
            return;
        };
        let guest = self.dlp_guest.get_or_insert_with(|| zakuro_core::download_play::Guest::new(room.link()));
        guest.poll();
        match guest.end() {
            Some(zakuro_core::download_play::Phase::Begun { child, reboot }) => {
                let own = self.dlp_own.take();
                let path = match child {
                    Some(child) => self.keep_child(&child),
                    None => own.ok_or_else(|| "the game to download went missing".to_owned()),
                };
                let started = path.and_then(|path| {
                    self.wireless_reboot = Some(reboot);
                    self.play(&path)
                });
                if let Err(error) = started {
                    self.wireless_reboot = None;
                    self.menus.message = Some(format!("Download Play could not start the game, {error}."));
                }
            }
            Some(zakuro_core::download_play::Phase::Failed(why)) => {
                self.dlp_own = None;
                self.menus.message = Some(format!("Download Play stopped, {why}."));
            }
            _ => {}
        }
    }

    /// takes part in the Download Play offer at index, with the player's own
    /// copy of the child when the folder has one.
    fn join_download_play(&mut self, index: usize) {
        let node = zakuro_core::download_play::node(self.settings.console_id, &self.nickname());
        let Some(guest) = &mut self.dlp_guest else { return };
        let Some(heard) = guest.offers().get(index) else { return };
        let (host, child) = (heard.host, heard.offer.child);
        self.dlp_own = self.library.children.iter().find(|own| own.title_id == child).map(|own| own.path.clone());
        guest.join(host, node, self.dlp_own.is_some());
    }

    /// keeps a child the host sent, for it to run from.
    fn keep_child(&self, child: &[u8]) -> Result<PathBuf, String> {
        let cia = zakuro_fs::Cia::read(child).map_err(|_| "the host sent something that isn't a game".to_owned())?;
        let folder = self.data_dir.clone().unwrap_or_else(std::env::temp_dir).join("dlp");
        let path = folder.join(format!("{:016X}.cia", cia.title_id));
        std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&path, child)).map_err(|error| error.to_string())?;
        Ok(path)
    }

    /// the directory of the running game's saved states.
    fn states_dir(&self) -> Option<PathBuf> {
        let program_id = self.game.as_ref()?.system.title.as_ref()?.program_id();
        Some(self.data_dir.as_ref()?.join("states").join(format!("{program_id:016X}")))
    }

    /// the file of a slot (1..=9) of the running game's saved states.
    fn state_path(&self, slot: u8) -> Option<PathBuf> {
        let slot = slot.clamp(1, 9);
        Some(self.states_dir()?.join(format!("{slot}.state")))
    }

    /// discards any legacy save-state files outside slots 1..=9 for the running game.
    fn prune_extra_save_states(&mut self) {
        self.menus.slot = self.menus.slot.clamp(1, 9);
        if let Some(dir) = self.states_dir() {
            prune_extra_save_states_in_dir(&dir);
        }
    }

    /// saves the running game's state to the slot chosen.
    fn save_state(&mut self) {
        if self.in_multiplayer_session() {
            self.menus.toast = Some(("Save states are disabled in multiplayer.".into(), Instant::now()));
            return;
        }
        self.menus.slot = self.menus.slot.clamp(1, 9);
        let slot = self.menus.slot;
        let Some(path) = self.state_path(slot) else { return };
        let Some(game) = &mut self.game else { return };
        let started = Instant::now();
        let saved = game.system.save_state().and_then(|bytes| {
            let parent = path.parent().expect("a state's file is in a folder");
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            // written beside it first, a state cut short never takes the
            // place of a whole one
            let partial = path.with_extension("state.new");
            std::fs::write(&partial, &bytes).and_then(|()| std::fs::rename(&partial, &path)).map_err(|error| error.to_string())
        });
        match saved {
            Ok(()) => {
                log::info!("saved the state to {} in {:?}", path.display(), started.elapsed());
                self.menus.toast = Some((format!("Saved to slot {slot}"), Instant::now()));
            }
            Err(error) => self.menus.message = Some(format!("The state could not be saved, {error}")),
        }
        // the time it took is not the game's to make up
        self.next_frame = Instant::now();
    }

    /// Dev-only hotkey handler (`F6` = prev segment, `F7` = next segment) that
    /// steps through the active Kid Icarus: Uprising solo chapter sequence
    /// (Air ↔ Land ↔ Boss). Compiled out of dist/release builds.
    #[cfg(any(debug_assertions, feature = "dev-tools"))]
    fn debug_step_kiu_segment(&mut self, delta: i8) {
        if self.in_multiplayer_session() {
            self.menus.toast = Some(("[DEV] Stage step disabled in multiplayer".into(), Instant::now()));
            return;
        }
        let Some(game) = &mut self.game else { return };
        if !game.is_kiu {
            return;
        }
        if game.kiu.out_of_play > 90 {
            self.menus.toast = Some(("[DEV] Enter a solo chapter first".into(), Instant::now()));
            return;
        }
        match kiu_common::debug_step_chapter_segment(&mut game.system.memory, delta) {
            Ok(msg) => {
                log::info!("{msg}");
                self.menus.toast = Some((msg, Instant::now()));
            }
            Err(reason) => {
                let msg = format!("[DEV] Stage step skipped: {reason}");
                log::info!("{msg}");
                self.menus.toast = Some((msg, Instant::now()));
            }
        }
    }

    /// loads the running game's state from the slot chosen.
    fn load_state(&mut self) {
        if self.in_multiplayer_session() {
            self.menus.message = Some("Save states cannot be loaded while connected to a multiplayer room.".into());
            return;
        }
        zakuro_core::services::shared_font::ensure_hd_sheets_registered();
        self.menus.slot = self.menus.slot.clamp(1, 9);
        let slot = self.menus.slot;
        let Some(path) = self.state_path(slot) else { return };
        let Some(game) = &mut self.game else { return };
        let loaded = std::fs::read(&path)
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::NotFound => format!("Slot {slot} has no state saved."),
                _ => format!("The state could not be read, {error}"),
            })
            .and_then(|bytes| game.system.load_state(&bytes).map_err(|error| format!("The state could not be loaded, {error}.")));
        match loaded {
            Ok(()) => {
                log::info!("loaded the state from {}", path.display());
                #[cfg(not(target_os = "horizon"))]
                {
                    game.recomp_ach.casual("save_state");
                    self.menus.achievements.store.mark_session_casual("save_state");
                }
                game.kiu.on_state_loaded();
                game.game_mode = 0;
                game.prev_native_60fps_active = false;
                if game.is_kiu {
                    kiu_common::reset_60fps_runtime_state();
                }
                self.replay_epoch = game.system.replay_epoch();
                self.replay_start = Instant::now();
                self.last_replay_rendered = None;
                self.last_coupled_present = None;
                self.keyboard.clear_game();
                self.gamepads.clear_kiu_game();
                self.manual_aim_off = false;
                self.sprint.reset();
                self.menus.toast = Some((format!("Loaded slot {slot}"), Instant::now()));
                self.menus.menu_open = false;
                if let Some(audio) = &self.audio {
                    audio.clear();
                }
            }
            Err(error) => self.menus.message = Some(error),
        }
        self.next_frame = Instant::now();
    }

    /// the file of the running game's cheats.
    fn cheats_path(&self) -> Option<PathBuf> {
        let program_id = self.game.as_ref()?.system.title.as_ref()?.program_id();
        Some(zakuro_core::cheats::path(self.data_dir.as_ref()?, program_id))
    }

    /// writes the running game's cheats to their file.
    fn save_cheats(&mut self) {
        let (Some(path), Some(game)) = (self.cheats_path(), &self.game) else { return };
        if let Err(error) = zakuro_core::cheats::save(&path, &game.system.cheats) {
            self.menus.message = Some(format!("The cheats can't be saved: {error}"));
        }
    }

    /// the menus, and the actions they asked for, done.
    fn interface(&mut self, event_loop: &ActiveEventLoop) -> Overlay {
        // when each of the 9 state slots (1..=9) was saved, while the pause menu shows them
        self.menus.slot = self.menus.slot.clamp(1, 9);
        let slot_saved: [Option<String>; 9] = std::array::from_fn(|idx| {
            let slot = (idx + 1) as u8;
            self.menus
                .menu_open
                .then(|| self.state_path(slot))
                .flatten()
                .and_then(|path| std::fs::metadata(path).ok()?.modified().ok())
                .map(ago)
        });
        let screens = self.screens();
        let was_overlay_open = self.overlay_open();
        let keyboard_open = self.keyboard_open();
        let has_secondary = self.active_secondary_screen().is_some();
        let (Some(gui), Some(window)) = (&mut self.gui, &self.window) else { return Overlay::default() };
        let queued_ime = android_bridge::take_ime_events();
        if !queued_ime.is_empty() && (keyboard_open || gui.wants_keyboard()) {
            let ime_events = android_ime_egui_events(queued_ime);
            if !ime_events.is_empty() {
                gui.queue_pad_events(ime_events);
            }
        }
        let show_fps = self.settings.show_fps;
        let display_fps = if self.shown_fps > 0.0 { self.shown_fps } else { self.game.as_ref().map_or(0.0, |g| g.fps) };
        let game = self.game.as_ref().map(|game| (game.name.clone(), display_fps, game.system.recompiled.is_some()));
        let fast = self.fast_forwarding;
        let keyboard = self.game.as_ref().and_then(|game| game.system.keyboard_request().cloned());
        let lan_rooms = if self.menus.multiplayer_open {
            let local_nonce = self.room.as_ref().and_then(|r| r.lan_nonce());
            let browser = self
                .lan_browser
                .get_or_insert_with(|| lan_discovery::LanBrowser::start(local_nonce));
            browser.update_local_nonce(local_nonce);
            browser.rooms()
        } else {
            self.lan_browser = None;
            Vec::new()
        };
        let room_connecting = self.room_connecting.is_some();
        let room = self
            .room
            .as_ref()
            .filter(|_| self.menus.multiplayer_open || self.game.is_some())
            .map(|active| {
                let members = active.members();
                let self_mac = active.mac();
                let path_info = active.p2p_path_info();
                menus::RoomView {
                    name: active.room_name(),
                    description: active.room_description(),
                    address: active.room_address(),
                    download_play: self
                        .menus
                        .multiplayer_open
                        .then(|| {
                            self.dlp_guest
                                .as_ref()
                                .map(|guest| download_play_view(guest, &members, &self.library))
                        })
                        .flatten(),
                    members: members
                        .into_iter()
                        .map(|member| {
                            let peer_path = if member.mac != self_mac {
                                active.peer_path_info(member.mac)
                            } else {
                                None
                            };
                            menus::RoomMemberView {
                                is_self: member.mac == self_mac,
                                nickname: member.nickname,
                                game: member.game,
                                mac: member.mac,
                                path_is_direct: peer_path
                                    .as_ref()
                                    .is_some_and(p2p::P2pPathInfo::is_direct),
                                path_label: peer_path.map(|p| p.member_label()),
                            }
                        })
                        .collect(),
                    port: active.lan_port(),
                    invite_code: active.invite_code().map(str::to_owned),
                    ping_ms: active.ping_ms(),
                    transport: active.transport_label(),
                    ip_protected: active.ip_protected(),
                    path_is_direct: path_info
                        .as_ref()
                        .is_some_and(p2p::P2pPathInfo::is_direct),
                    path_badge: path_info.as_ref().map(p2p::P2pPathInfo::badge_tag),
                    path_label: path_info.map(|p| p.short_label()),
                    region: active.room_region(),
                    is_host: active.is_host(),
                    has_password: self.room_has_password,
                    chat_lines: active.chat_lines(),
                    supports_chat: active.supports_chat(),
                }
            });
        let cheats = self.game.as_ref().filter(|_| self.menus.cheats_open).map(|game| {
            game.system.cheats.iter().map(|cheat| (cheat.name.clone(), cheat.enabled, cheat.notes.join("\n"), cheat.builtin)).collect::<Vec<_>>()
        });
        // where the controls can go, the window's pixels no screen covers, while
        // a game runs without the 3D, which places the screens otherwise
        let eff_top_width = kiu_common::effective_top_width(
            {
                let s = window.inner_size();
                let eye_w = if self.settings.stereo == settings::Stereo3d::SideBySide {
                    (s.width / 2).max(1)
                } else {
                    s.width
                };
                self.settings.top_shape.width_for_viewport(eye_w, s.height)
            },
            screens,
            self.game.as_ref().is_some_and(|g| g.is_kiu && g.kiu.on_title),
        );
        let free = (menus::CONTROLS_HINT_ENABLED && self.game.is_some() && self.settings.show_controls &&self.settings.stereo == settings::Stereo3d::Off)
            .then(|| {
                let size = window.inner_size();
                let (top, bottom) =
                    layout(size.width, size.height, screens, eff_top_width, self.settings.integer_scale);
                free_regions(size.width as f32, size.height as f32, &[top, bottom].into_iter().flatten().collect::<Vec<_>>())
            })
            .unwrap_or_default();
        let aim = match self.keyboard.aim_mode() {
            Some(AimMode::Air) => "2",
            Some(AimMode::Land) => "3",
            None => "1",
        };
        let warming = self.game.as_ref().and(warm::progress());
        let compile_status = match &self.kiu_launcher {
            KiuLauncher::Compiling(job) => Some(job.ui_status()),
            _ => None,
        };
        let (kiu_notice, kiu_hovered) = match &self.kiu_launcher {
            KiuLauncher::NeedsRom { notice, hovered_file } => (notice.as_ref(), *hovered_file),
            _ => (None, false),
        };
        let kiu_mode = self.kiu_mode;
        let show_title_version_badge = self.game.as_ref().is_some_and(|g| g.is_kiu && g.kiu.on_title)
            && !self.menus.menu_open
            && !self.menus.settings_open
            && !self.menus.options_open
            && !self.menus.hud_editor_open
            && !self.menus.changelog_open
            && !self.menus.cheats_open
            && !self.menus.multiplayer_open
            && !{
                #[cfg(not(target_os = "horizon"))]
                {
                    self.menus.achievements_open
                }
                #[cfg(target_os = "horizon")]
                {
                    false
                }
            }
            && keyboard.is_none();
        let show_pause_hide_hint = self.game.as_ref().is_some_and(|g| {
            g.is_kiu
                && g.kiu.layout == zakuro_gpu::ScreenLayout::Pause
                && !g.kiu.pause_hidden
                && g.kiu.pause_sub < 9
        }) && !self.menus.menu_open
            && !self.menus.settings_open
            && !self.menus.options_open
            && !self.live_keys.binds(KeyCode::KeyH);
        let unified_controls_state = self
            .game
            .as_ref()
            .filter(|g| g.is_kiu && g.kiu.layout == zakuro_gpu::ScreenLayout::UnifiedMenu)
            .filter(|_| {
                !self.menus.menu_open
                    && !self.menus.settings_open
                    && !self.menus.options_open
                    && !self.menus.hud_editor_open
                    && !self.menus.changelog_open
                    && !self.menus.cheats_open
                    && !self.menus.multiplayer_open
                    && keyboard.is_none()
            })
            .map(|g| g.kiu.effective_unified_sub());
        let mut unified_mode_clicked = false;
        let mut unified_peek_clicked = false;
        let show_how_to_play_skip_hint = !has_secondary
            && self.game.as_ref().is_some_and(|g| {
                g.is_kiu
                    && g.kiu.how_to_play.is_some()
                    && g.kiu.layout == zakuro_gpu::ScreenLayout::TopOnly
            })
            && !self.menus.menu_open
            && !self.menus.settings_open
            && !self.menus.options_open
            && keyboard.is_none();
        let mut how_to_play_skip_clicked = false;
        let was_settings_view = self.menus.settings_open || self.menus.options_open;
        if !was_settings_view {
            self.menus.hud_combat_mode = if self.game.as_ref().is_some_and(|g| g.flying) {
                settings::HudCombatMode::Air
            } else {
                settings::HudCombatMode::Ground
            };
        }
        gui.set_active_settings_tab(
            (self.menus.options_open || (kiu_mode && self.menus.settings_open))
                .then_some(self.menus.settings_tab.index()),
        );
        let pad_snapshot = self.gamepads.snapshot();
        if let Some(rx) = &self.ui_sfx_extract_rx {
            match rx.try_recv() {
                Ok(bank) => {
                    self.ui_sfx_bank = bank;
                    self.ui_sfx_extract_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.ui_sfx_extract_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(rx) = &self.hud_preview_extract_rx {
            match rx.try_recv() {
                Ok(dir) => {
                    self.hud_preview.reload_from_cache_dir(&dir);
                    zakuro_gpu::set_hud_preview_capture_mask(if self.hud_preview.is_rom_extracted() {
                        0
                    } else {
                        self.hud_preview.missing_mask()
                    });
                    self.hud_preview_extract_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.hud_preview_extract_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        #[cfg(not(target_os = "horizon"))]
        if let Some(rx) = &self.ach_portrait_extract_rx {
            match rx.try_recv() {
                Ok(dir) => {
                    self.menus.achievements.icons.set_cache_dir(Some(dir));
                    self.menus.achievements.icons.invalidate();
                    self.ach_portrait_extract_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.ach_portrait_extract_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        let preview_cache_dir = self.data_dir.as_deref().map(hud_preview::cache_dir);
        let draw_game_mode = self.game.as_ref().map_or(0, |g| g.game_mode);
        let gyro_pointer_at = self.gyro_pointer.position().filter(|_| {
            self.gyro_pointer_on
                && self.game.is_some()
                && !self.paused
                && !was_overlay_open
                && !keyboard_open
        });
        let in_together_practice = self
            .game
            .as_ref()
            .is_some_and(|g| g.is_kiu && g.kiu.in_together_practice);
        let window_fullscreen = self.active_window_mode.is_fullscreen_like();
        let practice_ui_clear = !self.menus.menu_open
            && !self.menus.settings_open
            && !self.menus.options_open
            && !self.menus.multiplayer_open
            && !self.menus.cheats_open
            && !self.menus.hud_editor_open
            && keyboard.is_none();
        let show_file_select_delete_slot = if self.game.as_ref().is_some_and(|g| {
            g.is_kiu
                && g.kiu.layout == zakuro_gpu::ScreenLayout::FileSelect
                && !g.kiu.file_modal
        }) {
            if !self.paused && practice_ui_clear {
                kiu_common::aot_overrides::file_select_deletable_slot()
            } else {
                None
            }
        } else {
            kiu_common::aot_overrides::clear_file_select_delete_state();
            None
        };
        let mut file_select_delete_clicked = false;
        let show_practice_pause_bar = in_together_practice
            && practice_ui_clear
            && self
                .game
                .as_ref()
                .is_some_and(|g| g.kiu.layout == zakuro_gpu::ScreenLayout::Pause);
        let show_practice_kit_hint = in_together_practice
            && practice_ui_clear
            && !cfg!(target_os = "android")
            && self.game.as_ref().is_some_and(|g| {
                g.kiu.layout == zakuro_gpu::ScreenLayout::Together
                    && g.kiu.together_sub == kiu_common::TOGETHER_SUB_PRACTICE
            });
        let practice_kit_hint_text = if self.live_keys.binds(KeyCode::Backspace) {
            "Esc · Players & Teams"
        } else {
            "Backspace · Players & Teams"
        };
        let together_badge_sub = self.game.as_ref().and_then(|g| {
            (g.is_kiu && g.kiu.layout == zakuro_gpu::ScreenLayout::Together).then_some(g.kiu.together_sub)
        });
        let bottom_peeking = self
            .game
            .as_ref()
            .is_some_and(|g| matches!(g.kiu.layout, zakuro_gpu::ScreenLayout::BottomOverTop | zakuro_gpu::ScreenLayout::BottomOnly));
        let in_active_battle = self
            .game
            .as_ref()
            .is_some_and(|g| g.is_kiu && g.out_of_play <= IN_PLAY_QUIET && g.game_mode != 0);
        let show_android_menu_btn = cfg!(target_os = "android")
            && self.game.is_some()
            && !self.touch_overlay.is_visible()
            && !(in_active_battle && self.gamepads.is_active())
            && !self.menus.menu_open
            && !self.menus.settings_open
            && !self.menus.options_open
            && !self.menus.cheats_open
            && !self.menus.multiplayer_open
            && keyboard.is_none();
        let android_menu_insets = if show_android_menu_btn {
            let native_sf = window.scale_factor().max(0.25) as f32;
            let ui_sf = gui.pixels_per_point().max(0.25);
            touch_safe_insets(native_sf, ui_sf)
        } else {
            [0.0; 4]
        };
        let touch_overlay = &self.touch_overlay;
        let sprint_latched = self.sprint.is_toggled();
        let (menus, library, settings, jobs, hud_preview, live_keys) =
            (&mut self.menus, &self.library, &mut self.settings, &self.jobs, &mut self.hud_preview, &self.live_keys);
        let captures = zakuro_gpu::take_hud_preview_captures();
        if !captures.is_empty() && !hud_preview.is_rom_extracted() {
            for cap in captures {
                hud_preview.ingest_rgba(
                    hud_preview::PreviewAssetKind::from_gpu(cap.kind),
                    cap.width,
                    cap.height,
                    cap.rgba,
                    preview_cache_dir.as_deref(),
                );
            }
            zakuro_gpu::set_hud_preview_capture_mask(hud_preview.missing_mask());
        }
        let mut actions = Vec::new();
        let mut pending_ui_sfx = Vec::new();
        let mut open_android_menu = false;
        let mut open_multiplayer_badge = false;
        let hide_cursor = !self.cursor_visible;
        let overlay = gui.frame(window, hide_cursor, |ui| {
            touch_overlay.draw(ui.ctx(), draw_game_mode, bottom_peeking, sprint_latched);
            if let Some((x, y)) = gyro_pointer_at {
                draw_gyro_pointer(ui.ctx(), x, y);
            }
            if show_android_menu_btn {
                let inset_right = android_menu_insets[2];
                let inset_top = android_menu_insets[1];
                egui::Area::new(egui::Id::new("android_floating_menu_btn"))
                    .order(egui::Order::Foreground)
                    .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-(10.0 + inset_right), 10.0 + inset_top))
                    .show(ui.ctx(), |ui| {
                        let btn_size = egui::vec2(40.0, 32.0);
                        let (rect, resp) = ui.allocate_exact_size(btn_size, egui::Sense::click());
                        let fill = if resp.is_pointer_button_down_on() {
                            egui::Color32::from_rgba_unmultiplied(46, 36, 28, 220)
                        } else {
                            egui::Color32::from_rgba_unmultiplied(20, 15, 12, 125)
                        };
                        let stroke = egui::Stroke::new(
                            1.2,
                            egui::Color32::from_rgba_unmultiplied(228, 198, 114, 155),
                        );
                        let painter = ui.painter();
                        painter.rect(
                            rect,
                            egui::CornerRadius::same(7),
                            fill,
                            stroke,
                            egui::StrokeKind::Inside,
                        );
                        // Crisp 3-line vector menu icon (no emojis).
                        let bar_stroke = egui::Stroke::new(
                            2.0,
                            egui::Color32::from_rgba_unmultiplied(243, 235, 221, 235),
                        );
                        let cx = rect.center().x;
                        let cy = rect.center().y;
                        for dy in [-5.5_f32, 0.0, 5.5] {
                            painter.line_segment(
                                [egui::pos2(cx - 8.5, cy + dy), egui::pos2(cx + 8.5, cy + dy)],
                                bar_stroke,
                            );
                        }
                        if resp.clicked() {
                            open_android_menu = true;
                        }
                    });
            }
            // the code still coming in from disk, which can hitch until it is
            if let Some(percent) = warming {
                egui::Area::new(egui::Id::new("warming"))
                    .anchor(egui::Align2::LEFT_BOTTOM, egui::vec2(8.0, -8.0))
                    .interactable(false)
                    .show(ui.ctx(), |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.label(egui::RichText::new(format!("Loading the game into memory, {percent}%")).small());
                        });
                    });
                ui.ctx().request_repaint();
            }
            if show_title_version_badge {
                let update_title_label = match &menus.update_state {
                    updater::UpdateState::Available(_) => Some("Update Available!"),
                    updater::UpdateState::ReadyToRestart { .. } => Some("Update Ready!"),
                    _ => None,
                };
                let badge_text = format!(
                    "v{} — {}",
                    updater::current_version(),
                    kiu_common::VERSION_TAGLINE
                );
                egui::Area::new(egui::Id::new("kiu_title_version_badge"))
                    .order(egui::Order::Foreground)
                    .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -12.0))
                    .show(ui.ctx(), |ui| {
                        ui.with_layout(egui::Layout::top_down(egui::Align::RIGHT), |ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            let shadow_col = egui::Color32::from_rgba_unmultiplied(0, 0, 0, 190);
                            if let Some(update_label) = update_title_label {
                                let ufont = egui::FontId::proportional(13.0);
                                let usize = ui.painter().layout_no_wrap(
                                    update_label.to_owned(),
                                    ufont.clone(),
                                    egui::Color32::WHITE,
                                ).size();
                                let upad = egui::vec2(6.0, 2.0);
                                let (urect, uresp) = ui.allocate_exact_size(
                                    usize + upad * 2.0,
                                    egui::Sense::click(),
                                );
                                let uhovered = uresp.hovered();
                                if uhovered {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                let upos = urect.min + upad;
                                let ufg = if uhovered {
                                    egui::Color32::from_rgba_unmultiplied(255, 245, 165, 255)
                                } else {
                                    egui::Color32::from_rgba_unmultiplied(255, 214, 72, 245)
                                };
                                let painter = ui.painter();
                                painter.text(
                                    upos + egui::vec2(1.4, 1.4),
                                    egui::Align2::LEFT_TOP,
                                    update_label,
                                    ufont.clone(),
                                    shadow_col,
                                );
                                painter.text(
                                    upos,
                                    egui::Align2::LEFT_TOP,
                                    update_label,
                                    ufont,
                                    ufg,
                                );
                                if uresp.on_hover_text("Click to open Settings → System to install").clicked() {
                                    menus.settings_tab = menus::SettingsTab::System;
                                    menus.options_open = true;
                                }
                            }
                            let font = egui::FontId::proportional(13.5);
                            let galley_size = ui.painter().layout_no_wrap(
                                badge_text.clone(),
                                font.clone(),
                                egui::Color32::WHITE,
                            ).size();
                            let pad = egui::vec2(6.0, 3.0);
                            let (rect, resp) = ui.allocate_exact_size(
                                galley_size + pad * 2.0,
                                egui::Sense::click(),
                            );
                            let hovered = resp.hovered();
                            if hovered {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            let text_pos = rect.min + pad;
                            let fg_col = if hovered {
                                egui::Color32::from_rgba_unmultiplied(255, 226, 110, 250)
                            } else {
                                egui::Color32::from_rgba_unmultiplied(245, 248, 255, 225)
                            };
                            let painter = ui.painter();
                            painter.text(
                                text_pos + egui::vec2(1.4, 1.4),
                                egui::Align2::LEFT_TOP,
                                &badge_text,
                                font.clone(),
                                shadow_col,
                            );
                            painter.text(
                                text_pos,
                                egui::Align2::LEFT_TOP,
                                &badge_text,
                                font,
                                fg_col,
                            );
                            if resp.on_hover_text("Click to view changelog").clicked() {
                                menus.changelog_open = true;
                            }
                        });
                    });
            }
            if show_pause_hide_hint {
                egui::Area::new(egui::Id::new("pause_hide_hint"))
                    .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-12.0, -10.0))
                    .interactable(false)
                    .show(ui.ctx(), |ui| {
                        egui::Frame::NONE
                            .fill(egui::Color32::from_rgba_unmultiplied(20, 15, 12, 188))
                            .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(228, 198, 114, 175)))
                            .corner_radius(5)
                            .inner_margin(egui::Margin::symmetric(9, 4))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new("H · Hide bottom screen")
                                        .small()
                                        .color(egui::Color32::from_rgb(243, 235, 221)),
                                );
                            });
                    });
            }
            if let Some(u_sub) = unified_controls_state {
                egui::Area::new(egui::Id::new("unified_menu_controls_pill"))
                    .order(egui::Order::Foreground)
                    .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-12.0, -10.0))
                    .show(ui.ctx(), |ui| {
                        egui::Frame::NONE
                            .fill(egui::Color32::from_rgba_unmultiplied(20, 15, 12, 192))
                            .stroke(egui::Stroke::new(
                                1.0,
                                egui::Color32::from_rgba_unmultiplied(228, 198, 114, 178),
                            ))
                            .corner_radius(5)
                            .inner_margin(egui::Margin::symmetric(8, 4))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    if u_sub < kiu_common::UNIFIED_SUB_PEEK_TOP {
                                        let mode_label = if u_sub == kiu_common::UNIFIED_SUB_OVERLAY {
                                            "V · Split View"
                                        } else {
                                            "V · Focus Overlay"
                                        };
                                        let mode_resp = ui
                                            .label(
                                                egui::RichText::new(mode_label)
                                                    .small()
                                                    .color(egui::Color32::from_rgb(243, 235, 221)),
                                            )
                                            .interact(egui::Sense::click());
                                        if mode_resp.hovered() {
                                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                        }
                                        if mode_resp.clicked() {
                                            unified_mode_clicked = true;
                                        }
                                        ui.label(
                                            egui::RichText::new("|")
                                                .small()
                                                .color(egui::Color32::from_rgba_unmultiplied(228, 198, 114, 140)),
                                        );
                                        let peek_resp = ui
                                            .label(
                                                egui::RichText::new("H · Fullscreen Top")
                                                    .small()
                                                    .color(egui::Color32::from_rgb(243, 235, 221)),
                                            )
                                            .interact(egui::Sense::click());
                                        if peek_resp.hovered() {
                                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                        }
                                        if peek_resp.clicked() {
                                            unified_peek_clicked = true;
                                        }
                                    } else {
                                        let show_resp = ui
                                            .label(
                                                egui::RichText::new("H / Click · Show Controls")
                                                    .small()
                                                    .color(egui::Color32::from_rgb(243, 235, 221)),
                                            )
                                            .interact(egui::Sense::click());
                                        if show_resp.hovered() {
                                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                        }
                                        if show_resp.clicked() {
                                            unified_peek_clicked = true;
                                        }
                                    }
                                });
                            });
                    });
            }
            if show_practice_pause_bar {
                let top_offset = if room.is_some() { 42.0 } else { 12.0 };
                egui::Area::new(egui::Id::new("kiu_practice_pause_bar"))
                    .order(egui::Order::Foreground)
                    .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-12.0, top_offset))
                    .show(ui.ctx(), |ui| {
                        menus::parchment_frame(6, 0.96).show(ui, |ui| {
                            if menus::parchment_button(
                                ui,
                                "Players & Teams",
                                egui::vec2(142.0, 26.0),
                                false,
                            )
                            .clicked()
                            {
                                actions.push(menus::Action::TogetherPracticePlayers);
                            }
                        });
                    });
            }
            if show_practice_kit_hint {
                let hint_y = (ui.ctx().content_rect().height() * 0.118).max(32.0) + 4.0;
                egui::Area::new(egui::Id::new("kiu_practice_kit_hint"))
                    .anchor(egui::Align2::LEFT_TOP, egui::vec2(10.0, hint_y))
                    .interactable(false)
                    .show(ui.ctx(), |ui| {
                        egui::Frame::NONE
                            .fill(egui::Color32::from_rgba_unmultiplied(20, 15, 12, 178))
                            .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(228, 198, 114, 165)))
                            .corner_radius(5)
                            .inner_margin(egui::Margin::symmetric(8, 3))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(practice_kit_hint_text)
                                        .small()
                                        .color(egui::Color32::from_rgb(243, 235, 221)),
                                );
                            });
                    });
            }
            if let Some(slot) = show_file_select_delete_slot {
                let right_offset = if show_android_menu_btn {
                    -(16.0 + android_menu_insets[2] + 48.0)
                } else {
                    -16.0
                };
                let top_offset = if show_android_menu_btn {
                    14.0 + android_menu_insets[1]
                } else {
                    14.0
                };
                egui::Area::new(egui::Id::new("kiu_file_select_delete_btn"))
                    .order(egui::Order::Foreground)
                    .anchor(egui::Align2::RIGHT_TOP, egui::vec2(right_offset, top_offset))
                    .show(ui.ctx(), |ui| {
                        let btn_size = egui::vec2(38.0, 34.0);
                        let (rect, resp) = ui.allocate_exact_size(btn_size, egui::Sense::click());
                        let (fill, stroke_col, icon_col) = if resp.is_pointer_button_down_on() {
                            (
                                egui::Color32::from_rgba_unmultiplied(112, 30, 26, 240),
                                egui::Color32::from_rgba_unmultiplied(244, 152, 134, 240),
                                egui::Color32::from_rgb(255, 240, 232),
                            )
                        } else if resp.hovered() {
                            (
                                egui::Color32::from_rgba_unmultiplied(84, 26, 24, 228),
                                egui::Color32::from_rgba_unmultiplied(238, 168, 132, 225),
                                egui::Color32::from_rgb(252, 234, 224),
                            )
                        } else {
                            (
                                egui::Color32::from_rgba_unmultiplied(20, 15, 12, 192),
                                egui::Color32::from_rgba_unmultiplied(228, 198, 114, 180),
                                egui::Color32::from_rgb(243, 235, 221),
                            )
                        };
                        let painter = ui.painter();
                        painter.rect(
                            rect,
                            egui::CornerRadius::same(7),
                            fill,
                            egui::Stroke::new(1.2, stroke_col),
                            egui::StrokeKind::Inside,
                        );
                        menu_icons::paint(
                            painter,
                            menu_icons::MenuIcon::Trash,
                            rect.center(),
                            17.0,
                            icon_col,
                        );
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if resp
                            .on_hover_ui(|ui| {
                                ui.label(
                                    egui::RichText::new(format!("Delete File {} (Del)", slot + 1))
                                        .small()
                                        .color(egui::Color32::from_rgb(245, 238, 224)),
                                );
                            })
                            .clicked()
                        {
                            file_select_delete_clicked = true;
                        }
                    });
            }
            if show_how_to_play_skip_hint {
                egui::Area::new(egui::Id::new("how_to_play_skip_hint"))
                    .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-14.0, -12.0))
                    .show(ui.ctx(), |ui| {
                        let resp = egui::Frame::NONE
                            .fill(egui::Color32::from_rgba_unmultiplied(20, 15, 12, 196))
                            .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(228, 198, 114, 185)))
                            .corner_radius(5)
                            .inner_margin(egui::Margin::symmetric(10, 5))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new("Skip · Start / Space / Esc")
                                        .small()
                                        .color(egui::Color32::from_rgb(245, 238, 224)),
                                );
                            })
                            .response
                            .interact(egui::Sense::click());
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if resp.clicked() {
                            how_to_play_skip_clicked = true;
                        }
                    });
            }
            if !free.is_empty() && !menus.menu_open {
                let points = ui.ctx().pixels_per_point();
                let rects: Vec<_> = free
                    .iter()
                    .map(|[x0, y0, x1, y1]| egui::Rect::from_min_max(egui::pos2(x0 / points, y0 / points), egui::pos2(x1 / points, y1 / points)))
                    .collect();
                menus::controls_hint(ui.ctx(), &rects, live_keys, aim);
            }
            match &game {
                Some((name, fps, recompiled)) => {
                    menus.in_multiplayer = room.is_some() || room_connecting;
                    menus.in_together_practice = in_together_practice;
                    menus.fullscreen = window_fullscreen;
                    if menus.in_multiplayer {
                        menus.cheats_open = false;
                    }
                    actions.extend(menus.game(ui, name, show_fps.then_some(*fps), *recompiled, fast, jobs, &slot_saved))
                }
                None if kiu_mode => {
                    let stage = match &compile_status {
                        Some((stage, fraction, detail)) => menus::KiuSetupStage::Compiling {
                            stage,
                            fraction: *fraction,
                            detail,
                        },
                        None => menus::KiuSetupStage::NeedsRom {
                            notice: kiu_notice,
                            hovered_file: kiu_hovered,
                        },
                    };
                    actions.extend(menus.kiu_setup(ui, &stage));
                }
                None => actions.extend(menus.library(ui, library, settings, jobs)),
            }
            actions.extend(menus.options(ui.ctx(), settings, Some(&pad_snapshot), hud_preview));
            actions.extend(menus.settings(ui.ctx(), settings));
            if let Some(room_view) = &room {
                if game.is_some()
                    && !menus.menu_open
                    && !menus.settings_open
                    && !menus.options_open
                    && !menus.cheats_open
                    && !menus.multiplayer_open
                    && !menus.hud_editor_open
                {
                    let badge_right = if show_android_menu_btn {
                        10.0 + android_menu_insets[2] + 48.0
                    } else if fast {
                        92.0
                    } else {
                        10.0
                    };
                    let badge_top = if show_android_menu_btn {
                        10.0 + android_menu_insets[1]
                    } else {
                        10.0
                    };
                    let (badge_anchor, badge_x, badge_y) = match together_badge_sub {
                        // Together menu screens (`0..=6`) & Final Standings (`11`): place neatly
                        // in the empty right margin of KIU's black bottom footer bar so it never
                        // collides with `Show/Hide Stats`, `LIGHT/DARK`, `RULES`, `OK!`, or
                        // Final Standings rows.
                        Some(sub)
                            if sub <= kiu_common::TOGETHER_SUB_RULES
                                || sub == kiu_common::TOGETHER_SUB_STANDINGS =>
                        (
                            kiu_multiplayer::RoomBadgeAnchor::BottomRight,
                            10.0,
                            3.0,
                        ),
                        // Practice Range (`7`): place in the empty black header gap between
                        // the rule pills and `PLAYERS / OPTIONS`.
                        Some(kiu_common::TOGETHER_SUB_PRACTICE) => (
                            kiu_multiplayer::RoomBadgeAnchor::TopCenter,
                            40.0,
                            4.0,
                        ),
                        // Match HUD (`10`), Victory Podium (`8`), Mystery Bonus (`9`), & Solo:
                        // top-right corner is clear of HUD chrome.
                        _ => (
                            kiu_multiplayer::RoomBadgeAnchor::TopRight,
                            badge_right,
                            badge_top,
                        ),
                    };
                    if kiu_multiplayer::draw_room_badge(
                        ui.ctx(),
                        room_view,
                        badge_anchor,
                        badge_x,
                        badge_y,
                    ) {
                        open_multiplayer_badge = true;
                    }
                }
            }
            #[cfg(not(target_os = "horizon"))]
            actions.extend(menus.achievements_modal(ui.ctx(), settings));
            menus.changelog_modal(ui.ctx());
            if menus.multiplayer_open {
                actions.extend(menus.multiplayer(
                    ui.ctx(),
                    settings,
                    room.as_ref(),
                    room_connecting,
                    &lan_rooms,
                ));
            }
            if let Some(cheats) = &cheats {
                actions.extend(menus.cheats(ui.ctx(), cheats));
            }
            if let Some(request) = &keyboard {
                actions.extend(menus.keyboard(ui.ctx(), request));
            }
            actions.extend(menus.compiler_offer(ui.ctx()));
            actions.extend(menus.backend_confirm(ui.ctx()));
            menus.message(ui.ctx());
            #[cfg(not(target_os = "horizon"))]
            menus.achievement_toast(ui.ctx());
            // Accumulate across multi-pass egui frames (e.g. first-time tab layout
            // sizing passes) so pass 2 never overwrites sounds emitted during pass 1.
            for kind in ui_sfx::take_pending(ui.ctx()) {
                if !pending_ui_sfx.contains(&kind) {
                    pending_ui_sfx.push(kind);
                }
            }
        });
        for kind in pending_ui_sfx {
            self.play_ui_sfx(kind);
        }
        self.library.changed = false;
        if how_to_play_skip_clicked {
            if let Some(game) = &mut self.game {
                game.kiu.request_how_to_play_skip();
            }
        }
        if file_select_delete_clicked {
            kiu_common::aot_overrides::request_file_select_delete();
        }
        if unified_mode_clicked {
            if let Some(game) = &mut self.game {
                if game.is_kiu && game.kiu.toggle_unified_mode() {
                    let sub = game.kiu.effective_unified_sub();
                    if let Some(backend) = &mut self.backend {
                        backend.set_unified_state(sub);
                    }
                    self.play_ui_sfx(ui_sfx::UiSfxKind::Click);
                }
            }
        }
        if unified_peek_clicked {
            if let Some(game) = &mut self.game {
                if game.is_kiu && game.kiu.toggle_pause_bottom() {
                    let sub = game.kiu.effective_unified_sub();
                    if let Some(backend) = &mut self.backend {
                        backend.set_unified_state(sub);
                    }
                    self.play_ui_sfx(ui_sfx::UiSfxKind::Click);
                }
            }
        }
        if open_android_menu {
            self.menus.menu_open = true;
            self.keyboard.release();
            self.touch_overlay.reset();
            self.play_ui_sfx(ui_sfx::UiSfxKind::Click);
        }
        if open_multiplayer_badge {
            self.menus.multiplayer_open = true;
            self.keyboard.release();
            self.touch_overlay.reset();
            self.play_ui_sfx(ui_sfx::UiSfxKind::Click);
        }
        for action in actions {
            self.act(action, event_loop);
        }
        let now_overlay_open = self.overlay_open();
        let now_settings_view = self.menus.settings_open || self.menus.options_open;
        if (was_overlay_open || self.overlay_was_open) && !now_overlay_open {
            self.gamepads.suppress_held_until_released();
            self.gamepads.discard_gyro_delta();
            if !self.keyboard_open() {
                if let Some(gui) = &mut self.gui {
                    gui.clear_pad_nav();
                }
            }
        } else if now_overlay_open && was_settings_view != now_settings_view {
            if let Some(gui) = &mut self.gui {
                if gui.pad_focus_visible() {
                    gui.request_initial_focus();
                }
            }
        }
        self.overlay_was_open = now_overlay_open;
        self.sync_android_ime();
        overlay
    }

    fn present(&mut self, event_loop: &ActiveEventLoop, high_fps_replay: bool) -> bool {
        let replay_start = self.replay_start;
        let replay_epoch = self.replay_epoch;
        let last_replay_rendered = self.last_replay_rendered;
        let uncapped_nonblocking = self.settings.fps_limit == FpsLimit::Uncapped
            && !self.backend.as_ref().is_some_and(Backend::waits_for_display);
        // In Uncapped + MAILBOX/IMMEDIATE mode, skip redundant `backend.present()`
        // calls while the replay fraction `t` has not advanced by at least `min_step`
        // (~1.0 ms = ~1000 Hz ceiling, smooth on 240/360/480 Hz displays while
        // preventing 2500-3500 Hz queue spin and `queue_lock` starvation).
        if uncapped_nonblocking && high_fps_replay && !self.menus.menu_open && !self.paused {
            if let Some(game) = &self.game {
                if game.system.replay_ready() {
                    let span = (FRAME_TIME * u32::from(game.system.replay_span_vblanks())).as_secs_f32();
                    let min_step = (0.001 / span).min(0.06);
                    let t = (Instant::now().saturating_duration_since(replay_start).as_secs_f32() / span).clamp(0.0, 1.0);
                    if last_replay_rendered
                        .is_some_and(|(ep, prev_t)| ep == replay_epoch && (t - prev_t).abs() < min_step)
                    {
                        return false;
                    }
                }
            }
        }
        self.sync_cursor_visibility();
        let probe = zakuro_gpu::stats::probe_start();
        let overlay = self.interface(event_loop);
        zakuro_gpu::stats::probe(zakuro_gpu::stats::P_UI, probe);
        // Re-read replay anchors after `interface()` so mutations from
        // `apply_settings()` or `load_state()` are never overwritten by stale locals.
        let replay_start = self.replay_start;
        let replay_epoch = self.replay_epoch;
        let mut last_replay_rendered = self.last_replay_rendered;
        let uncapped_nonblocking = self.settings.fps_limit == FpsLimit::Uncapped
            && !self.backend.as_ref().is_some_and(Backend::waits_for_display);
        let blank = |screen: Screen| ((std::sync::Arc::new(Vec::new()), screen.width(), screen.height()), None);
        // the right eye's picture only while the 3D shows
        let stereo = self.settings.stereo != settings::Stereo3d::Off;
        let active_sec = self.active_secondary_screen();
        let (top, bottom, right) = match &mut self.game {
            Some(game) => {
                if high_fps_replay && game.system.replay_ready() {
                    let span = (FRAME_TIME * u32::from(game.system.replay_span_vblanks())).as_secs_f32();
                    let min_step = if uncapped_nonblocking { (0.001 / span).min(0.06) } else { 0.002 };
                    let t = (Instant::now().saturating_duration_since(replay_start).as_secs_f32() / span).clamp(0.0, 1.0);
                    let reuse = last_replay_rendered
                        .is_some_and(|(ep, prev_t)| ep == replay_epoch && (t - prev_t).abs() < min_step);
                    if !reuse {
                        let probe = zakuro_gpu::stats::probe_start();
                        if game.system.prepare_replay(t) {
                            last_replay_rendered = Some((replay_epoch, t));
                        } else {
                            last_replay_rendered = None;
                        }
                        zakuro_gpu::stats::probe(zakuro_gpu::stats::P_REPLAY, probe);
                    }
                } else {
                    game.system.clear_replay_showing();
                    last_replay_rendered = None;
                }
                if let Some(sec_screen) = active_sec {
                    if game.frame != game.last_secondary_frame {
                        game.last_secondary_frame = game.frame;
                        let rgba = game.system.read_screen(sec_screen);
                        android_bridge::push_secondary_screen_frame(
                            &rgba,
                            sec_screen.width(),
                            sec_screen.height(),
                        );
                    }
                } else {
                    game.last_secondary_frame = u64::MAX;
                }
                let probe = zakuro_gpu::stats::probe_start();
                let screens = (
                    shown(&mut game.system, Screen::Top),
                    shown(&mut game.system, Screen::Bottom),
                    stereo.then(|| shown_right(&mut game.system)).flatten(),
                );
                zakuro_gpu::stats::probe(zakuro_gpu::stats::P_SCREENS, probe);
                screens
            }
            None => {
                last_replay_rendered = None;
                (blank(Screen::Top), blank(Screen::Bottom), None)
            }
        };
        self.last_replay_rendered = last_replay_rendered;
        let right = right.unwrap_or_else(|| blank(Screen::Top));
        let Some(backend) = &mut self.backend else { return true };
        let (((top, top_width, top_height), top_gpu), ((bottom, bottom_width, bottom_height), bottom_gpu)) = (top, bottom);
        let ((right, right_width, right_height), right_gpu) = right;
        // a picture read from memory that the presenter already has is not
        // copied up again: an empty one has it show what it has. only the
        // Vulkan presenter keeps its pictures that way
        let reuses = matches!(backend, present::Backend::Vulkan(_));
        let mut fresh = [true; 2];
        for (index, (pixels, gpu)) in [(&top, &top_gpu), (&bottom, &bottom_gpu)].into_iter().enumerate() {
            let uploaded = &mut self.uploaded_screens[index];
            if !reuses || gpu.is_some() || pixels.is_empty() {
                *uploaded = None;
            } else if uploaded.as_ref().is_some_and(|last| std::sync::Arc::ptr_eq(last, pixels)) {
                fresh[index] = false;
            } else {
                *uploaded = Some(pixels.clone());
            }
        }
        let top_pixels: &[u8] = if fresh[0] { &top } else { &[] };
        let bottom_pixels: &[u8] = if fresh[1] { &bottom } else { &[] };
        let probe = zakuro_gpu::stats::probe_start();
        let result = backend.present(
            ScreenImage { width: top_width, height: top_height, pixels: top_pixels, gpu: top_gpu },
            ScreenImage { width: bottom_width, height: bottom_height, pixels: bottom_pixels, gpu: bottom_gpu },
            ScreenImage { width: right_width, height: right_height, pixels: &right, gpu: right_gpu },
            &overlay,
        );
        zakuro_gpu::stats::probe(zakuro_gpu::stats::P_BACKEND, probe);
        if result.is_err() || !backend.last_present_submitted() {
            // If Vulkan failed or dropped the frame (resize, minimize, timeout),
            // it did not upload the new CPU screen pixels; re-upload on the next
            // frame so a paused screen can never stay stale.
            self.uploaded_screens = [None, None];
        }
        match result {
            Ok(()) | Err(PresentError::OutOfDate) => {}
            Err(error) => {
                log::error!("presentation failed: {error}");
                event_loop.exit();
            }
        }
        true
    }
}

/// what the multiplayer window shows of Download Play: the offers in the
/// room, and where the guest is.
fn download_play_view(guest: &zakuro_core::download_play::Guest, members: &[zakuro_core::room::Member], library: &Library) -> menus::DlpView {
    use zakuro_core::download_play::Phase;
    let offers = guest
        .offers()
        .iter()
        .map(|heard| {
            let offer = &heard.offer;
            let smdh = library::Smdh::parse(&offer.smdh);
            let own = library.children.iter().any(|own| own.title_id == offer.child);
            let blocked = if offer.guests >= offer.most {
                Some("The host's game takes no more guests.".to_owned())
            } else if !offer.sends_child && !own {
                Some(
                    "The game to download is encrypted on the card, so either player needs a decrypted copy of it: \
                     decrypt the .cia in the card's Download Play partition with GodMode9 and put it in the games folder."
                        .to_owned(),
                )
            } else {
                None
            };
            menus::OfferView {
                child: offer.child,
                title: smdh.as_ref().map(|smdh| smdh.name.clone()).filter(|name| !name.is_empty()).unwrap_or_else(|| format!("{:016X}", offer.child)),
                host: members.iter().find(|member| member.mac == heard.host).map(|member| member.nickname.clone()).unwrap_or_default(),
                icon: smdh.map(|smdh| smdh.icon),
                guests: offer.guests,
                most: offer.most,
                blocked,
            }
        })
        .collect();
    let doing = guest.phase().map(|phase| match phase {
        Phase::Asking => ("Asking the host to join.".to_owned(), None),
        Phase::Waiting => ("Joined. The game downloads once the host starts it.".to_owned(), None),
        Phase::Receiving { got, total } => ("Downloading the game.".to_owned(), Some(*got as f32 / (*total).max(1) as f32)),
        Phase::Ready => ("Ready. Waiting for the host to start the game.".to_owned(), None),
        Phase::Begun { .. } => ("Starting the game.".to_owned(), None),
        Phase::Failed(why) => (why.clone(), None),
    });
    menus::DlpView { offers, doing }
}

/// a screen as the presenter takes it, straight from the GPU when it shares
/// the renderer's device and the GPU drew what the screen shows, else its
/// pixels.
fn shown(system: &mut System, screen: Screen) -> (zakuro_core::Screen, Option<GpuScreen>) {
    if let Some(gpu) = system.gpu_screen(screen) {
        let scale = system.gpu.scale();
        return ((std::sync::Arc::new(Vec::new()), screen.width() * scale, screen.height() * scale), Some(gpu));
    }
    zakuro_gpu::stats::probe_count(zakuro_gpu::stats::P_CPU_SCREENS, 1);
    (system.read_screen_scaled(screen), None)
}

/// the top screen's picture for the right eye, as shown gives the screens,
/// when the game draws in 3D.
fn shown_right(system: &mut System) -> Option<(zakuro_core::Screen, Option<GpuScreen>)> {
    if let Some(gpu) = system.gpu_right_eye() {
        let scale = system.gpu.scale();
        return Some(((std::sync::Arc::new(Vec::new()), Screen::Top.width() * scale, Screen::Top.height() * scale), Some(gpu)));
    }
    system.read_right_eye_scaled().map(|screen| (screen, None))
}

/// keeps the renderer kind referenced even when a backend feature is off.
const _: RendererKind = RendererKind::Software;

#[cfg(test)]
mod tests {
    use zakuro_gpu::Viewport;

    fn viewport(x: f32, y: f32, width: f32, height: f32) -> Viewport {
        Viewport { x, y, width, height }
    }

    #[test]
    fn free_regions_are_the_margins_and_gaps_beside_the_screens() {
        // stacked in a wide window: margins left and right, wider beside the
        // narrower bottom screen
        let free = super::free_regions(1000.0, 960.0, &[viewport(100.0, 0.0, 800.0, 480.0), viewport(180.0, 480.0, 640.0, 480.0)]);
        assert!(free.contains(&[0.0, 0.0, 100.0, 480.0]));
        assert!(free.contains(&[0.0, 480.0, 180.0, 960.0]));
        assert!(free.contains(&[820.0, 480.0, 1000.0, 960.0]));
        // large top: the block above the small bottom screen, beside the top
        let free = super::free_regions(1120.0, 480.0, &[viewport(0.0, 0.0, 800.0, 480.0), viewport(800.0, 240.0, 320.0, 240.0)]);
        assert!(free.contains(&[800.0, 0.0, 1120.0, 240.0]));
        assert!(!free.iter().any(|[x0, _, _, _]| *x0 < 800.0), "nothing over the top screen");
    }

    use super::*;

    /// a frame goes unshown only while the game runs behind with a
    /// presenter that waits for the display, a few in a row at most.
    #[test]
    fn frames_go_unshown_only_when_showing_would_wait() {
        assert!(skips_showing(true, true, true, 0));
        assert!(skips_showing(true, true, true, MAX_SKIPPED - 1));
        assert!(!skips_showing(true, true, true, MAX_SKIPPED), "a few in a row at most");
        assert!(!skips_showing(true, true, false, 0), "mailbox shows every frame");
        assert!(!skips_showing(true, false, true, 0), "on time");
        assert!(!skips_showing(false, true, true, 0), "paused");
    }

    #[test]
    fn a_port_is_called_by_its_game_alone() {
        assert_eq!(window_title(true, Some(("Kid Icarus: Uprising", "60 fps"))), "Kid Icarus: Uprising - 60 fps");
        assert_eq!(window_title(false, Some(("Kid Icarus: Uprising", "60 fps"))), "Zakuro - Kid Icarus: Uprising - 60 fps");
        assert_eq!(window_title(false, None), "Zakuro");
    }

    #[test]
    fn inverted_aim_turns_only_the_vertical_round() {
        assert_eq!(aim_delta((4.0, 2.0), 1.5, false, false), (6.0, 3.0));
        assert_eq!(aim_delta((4.0, 2.0), 1.5, false, true), (6.0, -3.0));
        assert_eq!(aim_delta((4.0, 2.0), 1.5, true, false), (-6.0, 3.0));
        assert_eq!(aim_delta((4.0, 2.0), 1.5, true, true), (-6.0, -3.0));
    }

    #[test]
    fn leaving_the_window_pauses_and_keeps_the_aim_as_the_settings_say() {
        let land = Some(AimMode::Land);
        assert_eq!(leave(true, false, land, true), Away { paused: true, aim: land });
        assert_eq!(leave(false, false, land, true), Away { paused: false, aim: land }, "no pause asked for");
        assert_eq!(leave(true, true, land, true), Away { paused: false, aim: land }, "a pause of the player's own stays theirs");
        assert_eq!(leave(true, false, land, false), Away { paused: true, aim: None }, "no mouse taken back");
        assert_eq!(leave(true, false, None, true), Away { paused: true, aim: None }, "no aim to take back");
    }

    #[test]
    fn kiu_cache_path_uses_format_version_program_id_and_text_hash() {
        let dir = Path::new("/tmp/zakuro-data");
        let path = kiu_cache_path(Some(dir), 0x0004_0000_0003_0100, 0xD6E0_28C6_175A_2B07);
        assert_eq!(
            path,
            PathBuf::from(format!(
                "/tmp/zakuro-data/cache/aot_v{}_{}_0004000000030100_D6E028C6175A2B07.aot",
                zakuro_core::zakuro_aot::FORMAT_VERSION,
                std::env::consts::ARCH,
            ))
        );
    }

    #[test]
    fn kiu_aot_cache_save_and_load_roundtrips_and_rejects_mismatch() {
        let dir = std::env::temp_dir().join(format!("zakuro-kiu-cache-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let program_id = kiu_common::KIU_USA_PROGRAM_ID;
        let text_hash = kiu_common::KIU_USA_TEXT_HASH;
        let cache_path = kiu_cache_path(Some(&dir), program_id, text_hash);

        let image = zakuro_core::zakuro_aot::AotImage {
            program_id,
            text_hash,
            enter_offset: 0,
            code: vec![0xC3; 16],
            entries: vec![(0x0010_0000, 0)],
            origins: zakuro_core::zakuro_aot::discover::OriginData {
                owners: vec![u32::MAX],
                ..Default::default()
            },
        };
        save_kiu_aot_cache(&cache_path, &image).unwrap();
        assert!(cache_path.is_file());
        assert!(!cache_path.with_extension("aot.tmp").exists());

        let loaded = load_kiu_aot_cache(&cache_path, program_id, text_hash);
        assert!(loaded.is_some());

        // Header mismatch removes stale file and returns None.
        assert!(load_kiu_aot_cache(&cache_path, program_id, text_hash ^ 1).is_none());
        assert!(!cache_path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn kiu_rom_import_copies_atomically_updates_progress_and_cleans_stale_ext() {
        use std::sync::atomic::Ordering::Relaxed;

        let dir = std::env::temp_dir().join(format!("zakuro-kiu-import-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let data_dir = dir.join("data");
        let src_dir = dir.join("downloads");
        std::fs::create_dir_all(&src_dir).unwrap();

        assert_eq!(
            kiu_imported_rom_path(&data_dir, Path::new("/any/KIU.3DS")),
            data_dir.join("game").join("kid_icarus_uprising.3ds")
        );
        assert_eq!(
            kiu_imported_rom_path(&data_dir, Path::new("/any/KIU.unknown")),
            data_dir.join("game").join("kid_icarus_uprising.cci")
        );
        assert!(find_imported_kiu_rom(&data_dir).is_none());

        let src_cci = src_dir.join("kiu_usa.cci");
        let payload_cci: Vec<u8> = (0..128 * 1024).map(|i| (i % 251) as u8).collect();
        std::fs::write(&src_cci, &payload_cci).unwrap();

        let progress = KiuCompileProgress {
            copy_done: std::sync::atomic::AtomicU64::new(0),
            copy_total: std::sync::atomic::AtomicU64::new(0),
            importing: std::sync::atomic::AtomicBool::new(false),
            done: std::sync::atomic::AtomicUsize::new(0),
            total: std::sync::atomic::AtomicUsize::new(0),
            stage: std::sync::atomic::AtomicU8::new(KIU_STAGE_IMPORTING),
        };
        let imported = import_kiu_rom(&src_cci, &data_dir, Some(&progress)).unwrap();
        assert_eq!(imported, data_dir.join("game").join("kid_icarus_uprising.cci"));
        assert_eq!(std::fs::read(&imported).unwrap(), payload_cci);
        assert!(!imported.with_extension("cci.tmp").exists());
        assert!(progress.importing.load(Relaxed));
        assert_eq!(progress.copy_total.load(Relaxed), payload_cci.len() as u64);
        assert_eq!(progress.copy_done.load(Relaxed), payload_cci.len() as u64);
        assert_eq!(find_imported_kiu_rom(&data_dir), Some(imported.clone()));

        // Deleting the original file leaves the imported copy intact.
        std::fs::remove_file(&src_cci).unwrap();
        assert_eq!(std::fs::read(&imported).unwrap(), payload_cci);

        // Re-importing the already-imported file is a fast no-op.
        let same = import_kiu_rom(&imported, &data_dir, None).unwrap();
        assert_eq!(same, imported);

        // Importing a replacement dump with a different extension replaces the old copy cleanly.
        let src_3ds = src_dir.join("kiu_rev1.3ds");
        let payload_3ds = vec![0xA5u8; 4096];
        std::fs::write(&src_3ds, &payload_3ds).unwrap();
        let imported_3ds = import_kiu_rom(&src_3ds, &data_dir, None).unwrap();
        assert_eq!(imported_3ds, data_dir.join("game").join("kid_icarus_uprising.3ds"));
        assert_eq!(std::fs::read(&imported_3ds).unwrap(), payload_3ds);
        assert!(!imported.exists(), "stale previous extension copy should be removed");
        assert_eq!(find_imported_kiu_rom(&data_dir), Some(imported_3ds));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn kiu_rom_import_moves_temp_imported_and_preserves_external_files() {
        use std::sync::atomic::Ordering::Relaxed;

        let dir = std::env::temp_dir().join(format!("zakuro-kiu-temp-import-cleanup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let data_dir = dir.join("data");
        let temp_import_dir = data_dir.join("imported").join("rom");
        let external_dir = dir.join("external_roms");
        std::fs::create_dir_all(&temp_import_dir).unwrap();
        std::fs::create_dir_all(&external_dir).unwrap();

        // 1. Temporary Android SAF file inside `<data_dir>/imported/` is moved/cleaned up.
        let temp_src = temp_import_dir.join("kiu_saf.3ds");
        let temp_payload = vec![0x5Au8; 32 * 1024];
        std::fs::write(&temp_src, &temp_payload).unwrap();
        assert!(is_temp_imported_path(&temp_src, &data_dir));

        let progress = KiuCompileProgress {
            copy_done: std::sync::atomic::AtomicU64::new(0),
            copy_total: std::sync::atomic::AtomicU64::new(0),
            importing: std::sync::atomic::AtomicBool::new(false),
            done: std::sync::atomic::AtomicUsize::new(0),
            total: std::sync::atomic::AtomicUsize::new(0),
            stage: std::sync::atomic::AtomicU8::new(KIU_STAGE_IMPORTING),
        };
        let imported = import_kiu_rom(&temp_src, &data_dir, Some(&progress)).unwrap();
        assert_eq!(imported, data_dir.join("game").join("kid_icarus_uprising.3ds"));
        assert_eq!(std::fs::read(&imported).unwrap(), temp_payload);
        assert_eq!(progress.copy_total.load(Relaxed), temp_payload.len() as u64);
        assert_eq!(progress.copy_done.load(Relaxed), temp_payload.len() as u64);
        assert!(
            !temp_src.exists(),
            "temp SAF copy inside <data_dir>/imported/ must be moved/deleted after import"
        );

        // 2. External user file outside `<data_dir>/imported/` is NEVER deleted.
        let external_src = external_dir.join("my_backup.cci");
        let external_payload = vec![0xC3u8; 16 * 1024];
        std::fs::write(&external_src, &external_payload).unwrap();
        assert!(!is_temp_imported_path(&external_src, &data_dir));
        // Path traversal escaping `<data_dir>/imported/` must also return false.
        let traversal = data_dir
            .join("imported")
            .join("..")
            .join("..")
            .join("external_roms")
            .join("my_backup.cci");
        assert!(!is_temp_imported_path(&traversal, &data_dir));

        let imported_ext = import_kiu_rom(&external_src, &data_dir, None).unwrap();
        assert_eq!(imported_ext, data_dir.join("game").join("kid_icarus_uprising.cci"));
        assert_eq!(std::fs::read(&imported_ext).unwrap(), external_payload);
        assert!(
            external_src.is_file(),
            "external user ROM outside <data_dir>/imported/ must never be deleted"
        );
        assert_eq!(std::fs::read(&external_src).unwrap(), external_payload);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn android_ime_events_map_text_backspace_enter_and_escape() {
        use android_bridge::AndroidImeEvent;
        let events = android_ime_egui_events(vec![
            AndroidImeEvent::Text("Pit".to_owned()),
            AndroidImeEvent::Text(String::new()),
            AndroidImeEvent::SpecialKey(android_bridge::keycode::DEL),
            AndroidImeEvent::Text("!".to_owned()),
            AndroidImeEvent::SpecialKey(android_bridge::keycode::ENTER),
            AndroidImeEvent::SpecialKey(android_bridge::keycode::NUMPAD_ENTER),
            AndroidImeEvent::SpecialKey(android_bridge::keycode::ESCAPE),
            AndroidImeEvent::SpecialKey(9999),
        ]);
        assert_eq!(events.len(), 2 + 4 * 2);
        assert!(matches!(&events[0], egui::Event::Text(s) if s == "Pit"));
        assert!(matches!(
            events[1],
            egui::Event::Key { key: egui::Key::Backspace, pressed: true, .. }
        ));
        assert!(matches!(
            events[2],
            egui::Event::Key { key: egui::Key::Backspace, pressed: false, .. }
        ));
        assert!(matches!(&events[3], egui::Event::Text(s) if s == "!"));
        assert!(matches!(
            events[4],
            egui::Event::Key { key: egui::Key::Enter, pressed: true, .. }
        ));
        assert!(matches!(
            events[6],
            egui::Event::Key { key: egui::Key::Enter, pressed: true, .. }
        ));
        assert!(matches!(
            events[8],
            egui::Event::Key { key: egui::Key::Escape, pressed: true, .. }
        ));
    }

    #[test]
    fn android_ime_events_split_multiline_cheat_paste_into_enter_keys() {
        use android_bridge::AndroidImeEvent;
        let events = android_ime_egui_events(vec![AndroidImeEvent::Text(
            "00100000 00000001\r\n00100004 00000002".to_owned(),
        )]);
        assert_eq!(events.len(), 4);
        assert!(matches!(&events[0], egui::Event::Text(s) if s == "00100000 00000001"));
        assert!(matches!(
            events[1],
            egui::Event::Key { key: egui::Key::Enter, pressed: true, .. }
        ));
        assert!(matches!(
            events[2],
            egui::Event::Key { key: egui::Key::Enter, pressed: false, .. }
        ));
        assert!(matches!(&events[3], egui::Event::Text(s) if s == "00100004 00000002"));
    }

    #[test]
    fn cycle_land_camera_zoom_steps_through_default_far_and_very_far() {
        assert!((cycle_land_camera_zoom(0.85) - 1.35).abs() < 1e-6);
        assert!((cycle_land_camera_zoom(1.0) - 1.35).abs() < 1e-6);
        assert!((cycle_land_camera_zoom(1.35) - 1.70).abs() < 1e-6);
        assert!((cycle_land_camera_zoom(1.70) - 1.0).abs() < 1e-6);
        assert!((cycle_land_camera_zoom(f32::NAN) - 1.35).abs() < 1e-6);
    }

    #[test]
    fn hardware_kiu_defaults_scale_by_gpu_tier_and_display() {
        use zakuro_gpu::{GpuProfile, GpuTier, VulkanCompatInfo};
        let compat = VulkanCompatInfo::default();
        const NVIDIA: u32 = 0x10DE;
        const AMD: u32 = 0x1002;
        const INTEL: u32 = 0x8086;
        const APPLE: u32 = 0x106B;
        const ARM: u32 = 0x13B5;

        // High-VRAM NVIDIA discrete GPU on 4K monitor -> capped at 6x (1440p) auto-default, 16x AF, native 60 FPS + interp, 6x window.
        let mut s = Settings::default();
        apply_hardware_kiu_defaults_for_platform(
            &mut s,
            &GpuProfile { tier: GpuTier::Discrete, vendor_id: NVIDIA, device_local_mb: 8192, max_anisotropy: 16, name: "RTX".into(), compat: compat.clone() },
            Some(2160),
            Some(2160),
            false,
        );
        assert_eq!((s.resolution, s.scale, s.anisotropy, s.native_60fps, s.frame_interpolation), (6, 6, 16, true, true));

        // High-VRAM NVIDIA discrete GPU on 1440p monitor -> 6x (1440p), 4x window, 16x AF, native 60 FPS + interp.
        let mut s = Settings::default();
        apply_hardware_kiu_defaults_for_platform(
            &mut s,
            &GpuProfile { tier: GpuTier::Discrete, vendor_id: NVIDIA, device_local_mb: 8192, max_anisotropy: 16, name: "RTX".into(), compat: compat.clone() },
            Some(1440),
            Some(1440),
            false,
        );
        assert_eq!((s.resolution, s.scale, s.anisotropy, s.native_60fps, s.frame_interpolation), (6, 4, 16, true, true));

        // High-VRAM AMD discrete GPU on 1080p monitor -> 5x (1200p), 3x window, 16x AF, interp on, native 60 FPS off.
        let mut s = Settings::default();
        apply_hardware_kiu_defaults_for_platform(
            &mut s,
            &GpuProfile { tier: GpuTier::Discrete, vendor_id: AMD, device_local_mb: 8192, max_anisotropy: 16, name: "AMD Radeon RX 7800 XT".into(), compat: compat.clone() },
            Some(1080),
            Some(1080),
            false,
        );
        assert_eq!((s.resolution, s.scale, s.anisotropy, s.native_60fps, s.frame_interpolation), (5, 3, 16, false, true));

        // Entry-level 2 GiB NVIDIA discrete GPU on 1440p monitor -> capped at 4x, 8x AF, native 60 FPS + interp on.
        let mut s = Settings::default();
        apply_hardware_kiu_defaults_for_platform(
            &mut s,
            &GpuProfile { tier: GpuTier::Discrete, vendor_id: NVIDIA, device_local_mb: 2048, max_anisotropy: 16, name: "GT 1030".into(), compat: compat.clone() },
            Some(1440),
            Some(1440),
            false,
        );
        assert_eq!((s.resolution, s.anisotropy, s.native_60fps, s.frame_interpolation), (4, 8, true, true));

        // Apple Silicon M-series Pro/Max/Ultra unified memory (>=8 GiB integrated) on macOS Retina -> 6x, 16x AF, native 60 FPS + interp.
        let mut s = Settings::default();
        apply_hardware_kiu_defaults_for_platform(
            &mut s,
            &GpuProfile { tier: GpuTier::Integrated, vendor_id: APPLE, device_local_mb: 16384, max_anisotropy: 16, name: "Apple M2 Pro".into(), compat: compat.clone() },
            Some(1800),
            Some(900),
            true,
        );
        assert_eq!((s.resolution, s.scale, s.anisotropy, s.native_60fps, s.frame_interpolation), (6, 3, 16, true, true));

        // Base Apple M1-M4 on macOS -> 3x (720p), 8x AF, native 60 FPS + interp.
        let mut s = Settings::default();
        apply_hardware_kiu_defaults_for_platform(
            &mut s,
            &GpuProfile { tier: GpuTier::Integrated, vendor_id: APPLE, device_local_mb: 8192, max_anisotropy: 16, name: "Apple M1".into(), compat: compat.clone() },
            Some(1600),
            Some(800),
            true,
        );
        assert_eq!((s.resolution, s.anisotropy, s.native_60fps, s.frame_interpolation), (3, 8, true, true));

        let mut s = Settings::default();
        apply_hardware_kiu_defaults_for_platform(
            &mut s,
            &GpuProfile { tier: GpuTier::Integrated, vendor_id: APPLE, device_local_mb: 16384, max_anisotropy: 16, name: "Apple M3".into(), compat: compat.clone() },
            Some(1964),
            Some(982),
            true,
        );
        assert_eq!((s.resolution, s.anisotropy, s.native_60fps, s.frame_interpolation), (3, 8, true, true));

        let mut s = Settings::default();
        apply_hardware_kiu_defaults_for_platform(
            &mut s,
            &GpuProfile { tier: GpuTier::Integrated, vendor_id: APPLE, device_local_mb: 16384, max_anisotropy: 16, name: "Apple M4".into(), compat: compat.clone() },
            Some(1964),
            Some(982),
            true,
        );
        assert_eq!((s.resolution, s.anisotropy, s.native_60fps, s.frame_interpolation), (3, 8, true, true));

        let mut s = Settings::default();
        apply_hardware_kiu_defaults_for_platform(
            &mut s,
            &GpuProfile { tier: GpuTier::Integrated, vendor_id: APPLE, device_local_mb: 24576, max_anisotropy: 16, name: "Apple M4 Pro".into(), compat: compat.clone() },
            Some(1964),
            Some(982),
            true,
        );
        assert_eq!((s.resolution, s.anisotropy, s.native_60fps, s.frame_interpolation), (6, 16, true, true));

        assert_eq!(macos_qos_for_role("gpu"), MACOS_QOS_USER_INTERACTIVE);
        assert_eq!(macos_qos_for_role("shader"), MACOS_QOS_USER_INTERACTIVE);
        assert_eq!(macos_qos_for_role("shade"), MACOS_QOS_USER_INTERACTIVE);
        assert_eq!(macos_qos_for_role("compiler"), MACOS_QOS_USER_INITIATED);

        // High-RAM Windows laptop with older generic Radeon Vega iGPU exposing >=8 GiB WDDM memory
        // must stay at 3x (720p) + 8x AF, native 60 FPS off, interp on.
        let mut s = Settings::default();
        apply_hardware_kiu_defaults_for_platform(
            &mut s,
            &GpuProfile { tier: GpuTier::Integrated, vendor_id: AMD, device_local_mb: 15360, max_anisotropy: 16, name: "AMD Radeon(TM) Graphics".into(), compat: compat.clone() },
            Some(1080),
            Some(1080),
            false,
        );
        assert_eq!((s.resolution, s.anisotropy, s.native_60fps, s.frame_interpolation), (3, 8, false, true));

        // Modern RDNA3 iGPU (780M) with >=8 GiB unified memory scales to 5x on 1080p, 16x AF, native 60 FPS off, interp on.
        let mut s = Settings::default();
        apply_hardware_kiu_defaults_for_platform(
            &mut s,
            &GpuProfile { tier: GpuTier::Integrated, vendor_id: AMD, device_local_mb: 16384, max_anisotropy: 16, name: "AMD Radeon 780M Graphics".into(), compat: compat.clone() },
            Some(1080),
            Some(1080),
            false,
        );
        assert_eq!((s.resolution, s.anisotropy, s.native_60fps, s.frame_interpolation), (5, 16, false, true));

        // Integrated GPU (e.g. Steam Deck 800p / Ryzen iGPU) -> 3x (720p), 8x AF, interp on, native 60 FPS off.
        let mut s = Settings::default();
        apply_hardware_kiu_defaults_for_platform(
            &mut s,
            &GpuProfile { tier: GpuTier::Integrated, vendor_id: AMD, device_local_mb: 1024, max_anisotropy: 16, name: "RADV VANGOGH".into(), compat: compat.clone() },
            Some(800),
            Some(800),
            false,
        );
        assert_eq!((s.resolution, s.anisotropy, s.native_60fps, s.frame_interpolation), (3, 8, false, true));

        // Low-VRAM integrated GPU (<512 MiB) -> 3x, native 60 FPS off, interp off.
        let mut s = Settings::default();
        apply_hardware_kiu_defaults_for_platform(
            &mut s,
            &GpuProfile { tier: GpuTier::Integrated, vendor_id: INTEL, device_local_mb: 256, max_anisotropy: 4, name: "Intel UHD".into(), compat: compat.clone() },
            Some(1080),
            Some(1080),
            false,
        );
        assert_eq!((s.resolution, s.anisotropy, s.native_60fps, s.frame_interpolation), (3, 4, false, false));

        // Software / OpenGL fallback -> conservative 2x (480p), 1x AF, native 60 FPS off, interp off (even on macOS).
        let mut s = Settings::default();
        apply_hardware_kiu_defaults_for_platform(
            &mut s,
            &GpuProfile { tier: GpuTier::Software, vendor_id: 0, device_local_mb: 0, max_anisotropy: 1, name: "llvmpipe".into(), compat: compat.clone() },
            Some(1080),
            Some(1080),
            true,
        );
        assert_eq!((s.resolution, s.anisotropy, s.native_60fps, s.frame_interpolation), (2, 1, false, false));

        // High-tier mobile GPU (Mali-G715, native Vulkan 1.3) -> 2x (480p), 4x AF, native 60 FPS off, interp off.
        let mut s = Settings::default();
        apply_hardware_kiu_defaults_for_platform(
            &mut s,
            &GpuProfile { tier: GpuTier::Integrated, vendor_id: ARM, device_local_mb: 7258, max_anisotropy: 16, name: "Mali-G715".into(), compat: compat.clone() },
            Some(2400),
            Some(2400),
            false,
        );
        assert_eq!((s.resolution, s.anisotropy, s.native_60fps, s.frame_interpolation), (2, 4, false, false));

        // Low-tier / compatibility-fallback mobile GPU (Mali-G57 MC2) -> 1x (240p), 1x AF, native 60 FPS off, interp off.
        let mut s = Settings::default();
        let fallback_compat = zakuro_gpu::VulkanCompatInfo {
            using_compat_fallback: true,
            using_descriptor_pool_fallback: true,
            ..compat
        };
        apply_hardware_kiu_defaults_for_platform(
            &mut s,
            &GpuProfile { tier: GpuTier::Integrated, vendor_id: ARM, device_local_mb: 7622, max_anisotropy: 16, name: "Mali-G57 MC2".into(), compat: fallback_compat },
            Some(2388),
            Some(2388),
            false,
        );
        assert_eq!((s.resolution, s.anisotropy, s.native_60fps, s.frame_interpolation), (1, 1, false, false));
    }

    #[test]
    fn sanitize_relative_mouse_delta_rejects_absolute_coord_spikes_and_non_finite() {
        assert_eq!(sanitize_relative_mouse_delta((0.0, 0.0)), None);
        assert_eq!(sanitize_relative_mouse_delta((12.0, -7.5)), Some((12.0, -7.5)));
        assert_eq!(sanitize_relative_mouse_delta((800.0, -400.0)), Some((800.0, -400.0)));
        // Sunshine / Moonlight / RDP 0..65535 absolute coordinates leaked as relative deltas:
        assert_eq!(sanitize_relative_mouse_delta((32768.0, 32768.0)), None);
        assert_eq!(sanitize_relative_mouse_delta((2000.0, 0.0)), None);
        assert_eq!(sanitize_relative_mouse_delta((f64::NAN, 1.0)), None);
        assert_eq!(sanitize_relative_mouse_delta((1.0, f64::INFINITY)), None);
    }

    #[test]
    fn absolute_pointer_delta_deduplicates_relative_mice_and_guards_warps() {
        let now = Instant::now();
        // Pure absolute pointer (Wiimote IR / DolphinBar / Mouse Region) with no relative mouse motion:
        assert_eq!(
            absolute_pointer_delta((100.0, 100.0), (118.0, 92.0), true, None, now),
            Some((18.0, -8.0))
        );
        // Standard relative mouse fired 5ms ago -> suppress CursorMoved delta so mouse never double-moves:
        let recent = now.checked_sub(Duration::from_millis(5)).unwrap_or(now);
        assert_eq!(
            absolute_pointer_delta((100.0, 100.0), (118.0, 92.0), true, Some(recent), now),
            None
        );
        // After relative motion expires (>60ms), absolute pointer resumes smoothly:
        let stale = now.checked_sub(Duration::from_millis(100)).unwrap_or(now);
        assert_eq!(
            absolute_pointer_delta((100.0, 100.0), (118.0, 92.0), true, Some(stale), now),
            Some((18.0, -8.0))
        );
        // First cursor event after focus (has_cursor = false) or huge warp (>400px) ignored:
        assert_eq!(absolute_pointer_delta((0.0, 0.0), (120.0, 80.0), false, None, now), None);
        assert_eq!(absolute_pointer_delta((10.0, 10.0), (600.0, 400.0), true, None, now), None);
    }

    #[test]
    fn absolute_pointer_streak_ignores_brief_reentry_motion_and_triggers_on_sustained_absolute_input() {
        let mut streak = 0u8;
        // Brief 1-3 CursorMoved events on window re-entry must NOT unlock a normal mouse.
        for _ in 0..(ABSOLUTE_POINTER_STREAK - 1) {
            assert!(!bump_absolute_pointer_streak(&mut streak, true));
        }
        // Any paired relative motion resets the streak.
        assert!(!bump_absolute_pointer_streak(&mut streak, false));
        assert_eq!(streak, 0);
        // Sustained absolute-only CursorMoved events (Wiimote IR / tablet) trigger cleanly.
        for _ in 0..(ABSOLUTE_POINTER_STREAK - 1) {
            assert!(!bump_absolute_pointer_streak(&mut streak, true));
        }
        assert!(bump_absolute_pointer_streak(&mut streak, true));
    }

    #[test]
    fn windows_cursor_grab_stays_confined_and_filters_synthetic_warp() {
        assert_eq!(preferred_cursor_grab_mode(false, false, true), CursorGrabMode::None);
        assert_eq!(preferred_cursor_grab_mode(true, false, true), CursorGrabMode::Locked);
        assert_eq!(preferred_cursor_grab_mode(true, true, true), CursorGrabMode::Confined);
        assert_eq!(preferred_cursor_grab_mode(true, true, false), CursorGrabMode::None);

        let mut pending = Some((640.0, 360.0));
        assert!(!is_synthetic_cursor_warp(&mut pending, (680.0, 360.0)));
        assert!(pending.is_some());
        assert!(is_synthetic_cursor_warp(&mut pending, (641.0, 359.5)));
        assert!(pending.is_none());
        assert!(!is_synthetic_cursor_warp(&mut pending, (640.0, 360.0)));
    }

    #[test]
    fn keyboard_and_controller_sprint_modes_operate_independently() {
        use settings::SprintMode;
        let mut src = MoveSource::Keyboard;
        // KB in Toggle mode, Controller in Classic mode:
        // Moving on KB + tapping Shift -> Toggle mode + held.
        assert_eq!(
            resolve_active_sprint(SprintMode::ToggleButton, SprintMode::Classic, true, false, true, false, &mut src),
            (SprintMode::ToggleButton, true)
        );
        assert_eq!(src, MoveSource::Keyboard);
        // Switching to Controller left stick -> Classic mode (no stick-flick suppression!), button not held.
        assert_eq!(
            resolve_active_sprint(SprintMode::ToggleButton, SprintMode::Classic, false, true, false, false, &mut src),
            (SprintMode::Classic, false)
        );
        assert_eq!(src, MoveSource::Gamepad);
        // Controller in Hold mode, KB in Classic: clicking L3 engages Hold mode even while standing still.
        assert_eq!(
            resolve_active_sprint(SprintMode::Classic, SprintMode::HoldButton, false, false, false, true, &mut src),
            (SprintMode::HoldButton, true)
        );
        assert_eq!(src, MoveSource::Gamepad);
    }

    #[test]
    fn prefer_wide16x10_matches_steam_deck_and_laptop_16_by_10_monitors() {
        assert!(prefer_wide16x10(1280, 800));
        assert!(prefer_wide16x10(1920, 1200));
        assert!(prefer_wide16x10(2560, 1600));
        assert!(prefer_wide16x10(2880, 1800));
        assert!(!prefer_wide16x10(1920, 1080));
        assert!(!prefer_wide16x10(2560, 1080));
        assert!(!prefer_wide16x10(400, 240));
        assert!(!prefer_wide16x10(1280, 0));
    }

    #[test]
    fn coupled_60_interpolation_preserves_between_frames_on_asymmetric_fifo_pairs() {
        let start = Instant::now();
        let mut now = start;
        let mut next_frame = start;
        let mut skipped = 0u32;
        let mut dropped_between = 0u32;
        let mut dropped_total = 0u32;

        // Simulate 60 pairs (120 refreshes = ~2 s) of asymmetric 21 ms (even, t = 0.5)
        // + 12 ms (odd, t = 1.0) KIU frames under FIFO VSync (waits = true).
        for i in 0..120u32 {
            let showing_between = i % 2 == 0;
            let frame_work = if showing_between {
                Duration::from_millis(21)
            } else {
                Duration::from_millis(12)
            };
            now += frame_work;
            let unshown = step_coupled_60_pacing(now, &mut next_frame, true, true, skipped, true, showing_between);
            if unshown {
                skipped += 1;
                dropped_total += 1;
                if showing_between {
                    dropped_between += 1;
                }
            } else {
                skipped = 0;
            }
            // Model `sleep_until_precise(next_frame, playing)`.
            if next_frame > now {
                now = next_frame;
            }
        }

        assert_eq!(dropped_between, 0, "asymmetric 21 ms + 12 ms pairs must drop 0 t = 0.5 frames");
        assert_eq!(dropped_total, 0, "asymmetric 21 ms + 12 ms pairs must drop 0 total frames");
        assert_eq!(
            next_frame.duration_since(start),
            FRAME_TIME * 120,
            "next_frame must stay locked to 120 * FRAME_TIME without drifting"
        );

        // Without interpolation, a single 21 ms frame under FIFO VSync is still treated as behind.
        let mut plain_next = start;
        let plain_unshown = step_coupled_60_pacing(
            start + Duration::from_millis(21),
            &mut plain_next,
            true,
            true,
            0,
            false,
            false,
        );
        assert!(plain_unshown, "non-interpolated coupled_60 should still skip when > 1 FRAME_TIME behind");
    }

    #[test]
    fn coupled_60_interpolation_recovers_cleanly_from_genuine_multi_frame_lag() {
        let start = Instant::now();
        let mut now = start;
        let mut next_frame = start;
        let mut skipped = 0u32;

        // 1. A genuine > 2 * FRAME_TIME hitch (45 ms) must still skip presenting
        //    and re-anchor `next_frame` so subsequent 21 ms + 12 ms pairs drop 0 frames.
        now += Duration::from_millis(45);
        let hitched_unshown = step_coupled_60_pacing(now, &mut next_frame, true, true, skipped, true, true);
        assert!(hitched_unshown, "genuine > 2 * FRAME_TIME lag must still skip under FIFO");
        assert_eq!(next_frame, now, "next_frame must re-anchor after a genuine FIFO stall");
        skipped += 1;

        let mut post_hitch_dropped_between = 0u32;
        for i in 0..40u32 {
            let showing_between = i % 2 == 0;
            now += if showing_between {
                Duration::from_millis(21)
            } else {
                Duration::from_millis(12)
            };
            let unshown = step_coupled_60_pacing(now, &mut next_frame, true, true, skipped, true, showing_between);
            if unshown {
                skipped += 1;
                if showing_between {
                    post_hitch_dropped_between += 1;
                }
            } else {
                skipped = 0;
            }
            if next_frame > now {
                now = next_frame;
            }
        }
        assert_eq!(
            post_hitch_dropped_between, 0,
            "recovery after a single hitch must not drop subsequent t = 0.5 frames"
        );

        // 2. Sustained > 2 * FRAME_TIME overload (40 ms/frame) must skip up to MAX_SKIPPED,
        //    then still present a frame without letting `next_frame` pile up behind `now`.
        let mut lag_now = start;
        let mut lag_next = start;
        let mut lag_skipped = 0u32;
        for step in 0..=MAX_SKIPPED {
            lag_now += Duration::from_millis(40);
            let unshown = step_coupled_60_pacing(lag_now, &mut lag_next, true, true, lag_skipped, true, step % 2 == 0);
            if step < MAX_SKIPPED {
                assert!(unshown, "sustained > 2 * FRAME_TIME lag should skip frame {step}");
                lag_skipped += 1;
            } else {
                assert!(!unshown, "must still present a frame once MAX_SKIPPED is reached");
                lag_skipped = 0;
            }
            assert_eq!(lag_next, lag_now, "next_frame must stay re-anchored under sustained FIFO lag");
        }
    }

    #[test]
    fn coupled_60_mailbox_pacing_eliminates_60hz_display_overwrites_on_asymmetric_pairs() {
        assert!(coupled_60_sleep_before_present(false, Some(60_000)), "MAILBOX/IMMEDIATE must sleep before present");
        assert!(coupled_60_sleep_before_present(false, Some(120_000)), "MAILBOX/IMMEDIATE on 120 Hz must sleep before present");
        assert!(!coupled_60_sleep_before_present(true, Some(60_000)), "60 Hz FIFO presents before sleep");
        assert!(coupled_60_sleep_before_present(true, Some(90_000)), "90 Hz FIFO (e.g. Steam Deck OLED) must sleep before present");
        assert!(coupled_60_sleep_before_present(true, Some(120_000)), "120 Hz FIFO (e.g. ProMotion / Wayland / Android) must sleep before present");
        assert!(coupled_60_sleep_before_present(true, Some(144_000)), "144 Hz FIFO must sleep before present");
        assert!(coupled_60_sleep_before_present(true, None), "unknown refresh FIFO must sleep before present to avoid 1:3 judder");

        // Model 20 seconds (1200 frames = 600 even/odd interpolated KIU pairs) with
        // realistic asymmetric work (7.0 ms even 3D+twin VBlank, 0.5 ms odd VBlank,
        // 0.3 ms blit) sampled by a 60.000 Hz display (16.6667 ms VSync, MAILBOX latest-wins).
        let simulate_60hz_scanout = |sleep_before_present: bool| -> (u32, u32) {
            let start = Instant::now();
            let mut now = start;
            let mut next_frame = start;
            let mut presents: Vec<(Duration, u32)> = Vec::with_capacity(1200);

            for frame_id in 0..1200u32 {
                let showing_between = frame_id % 2 == 0;
                now += if showing_between {
                    Duration::from_micros(7_000)
                } else {
                    Duration::from_micros(500)
                };
                let unshown = step_coupled_60_pacing(now, &mut next_frame, true, false, 0, true, showing_between);
                assert!(!unshown, "MAILBOX never skips frames");
                if sleep_before_present && next_frame > now {
                    now = next_frame;
                }
                now += Duration::from_micros(300);
                presents.push((now.duration_since(start), frame_id));
                if !sleep_before_present && next_frame > now {
                    now = next_frame;
                }
            }

            // Sample at exact 60.000 Hz scanout ticks after warmup and count how many
            // `between` frames were overwritten before scanout + longest duplicate run.
            let display_period_ns: u128 = 1_000_000_000 / 60;
            let mut p_idx = 0usize;
            let mut last_shown: Option<u32> = None;
            let mut overwritten_between = 0u32;
            let mut prev_dup = false;
            let mut alt_dup_streak = 0u32;
            let mut max_alt_dup_streak = 0u32;

            for vblank in 5..1190u128 {
                let t_ns = vblank * display_period_ns;
                while p_idx + 1 < presents.len() && presents[p_idx + 1].0.as_nanos() <= t_ns {
                    p_idx += 1;
                }
                let shown_id = presents[p_idx].1;
                if let Some(prev_id) = last_shown {
                    if shown_id > prev_id + 1 {
                        for skipped_id in (prev_id + 1)..shown_id {
                            if skipped_id % 2 == 0 {
                                overwritten_between += 1;
                            }
                        }
                    }
                    let is_dup = shown_id == prev_id;
                    if is_dup != prev_dup {
                        alt_dup_streak += 1;
                        max_alt_dup_streak = max_alt_dup_streak.max(alt_dup_streak);
                    } else {
                        alt_dup_streak = 0;
                    }
                    prev_dup = is_dup;
                }
                last_shown = Some(shown_id);
            }
            (overwritten_between, max_alt_dup_streak)
        };

        let (legacy_overwritten, legacy_30fps_streak) = simulate_60hz_scanout(false);
        assert!(
            legacy_overwritten >= 200 && legacy_30fps_streak >= 60,
            "legacy present-before-sleep should reproduce Issue #54's multi-second 30 fps dropouts \
             (got overwritten={legacy_overwritten}, streak={legacy_30fps_streak})"
        );

        let (fixed_overwritten, fixed_30fps_streak) = simulate_60hz_scanout(true);
        assert_eq!(
            fixed_overwritten, 0,
            "sleep-before-present must never overwrite t = 0.5 between frames in MAILBOX"
        );
        assert!(
            fixed_30fps_streak <= 2,
            "sleep-before-present must eliminate sustained 30 fps stretches (got streak={fixed_30fps_streak})"
        );
    }

    #[test]
    fn coupled_60_mailbox_reanchors_after_hitch_without_bursting() {
        let start = Instant::now();
        let mut now = start;
        let mut next_frame = start;

        // Asymmetric 21 ms + 12 ms pairs stay locked to FRAME_TIME without drifting.
        for i in 0..20u32 {
            now += if i % 2 == 0 { Duration::from_millis(21) } else { Duration::from_millis(12) };
            assert!(!step_coupled_60_pacing(now, &mut next_frame, true, false, 0, true, i % 2 == 0));
            if next_frame > now {
                now = next_frame;
            }
        }
        assert_eq!(next_frame.duration_since(start), FRAME_TIME * 20);

        // A genuine 90 ms hitch re-anchors `next_frame` so subsequent frames don't rapid-fire into MAILBOX.
        now += Duration::from_millis(90);
        assert!(!step_coupled_60_pacing(now, &mut next_frame, true, false, 0, true, true));
        assert_eq!(next_frame, now, "MAILBOX must re-anchor after a > 2 * FRAME_TIME hitch");
    }

    #[test]
    fn cursor_visibility_hides_for_active_gamepad_after_closing_pause_and_settings() {
        // Active battle with gamepad: cursor hidden even when mouse aim is not engaged.
        assert!(should_hide_cursor(false, true, true, false, false, true, true, false, false));
        // Entering KIU pause menu or port settings/menu reveals cursor.
        assert!(!should_hide_cursor(false, true, true, true, false, true, true, true, false));
        assert!(!should_hide_cursor(false, true, true, false, true, true, true, true, false));
        // Closing KIU pause menu or port settings returns to battle -> cursor hides again (#49).
        assert!(should_hide_cursor(false, true, true, false, false, true, true, true, false));
        // Outside battle (Solo/Chapter menus) with gamepad: hidden after gamepad input,
        // immediately revealed once the player moves the mouse (`gamepad_hid_cursor == false`).
        assert!(should_hide_cursor(false, true, true, false, false, true, false, true, false));
        assert!(!should_hide_cursor(false, true, true, false, false, true, false, false, false));
        // Unfocused, paused, or manual aim release (`1`) always keeps cursor visible.
        assert!(!should_hide_cursor(false, false, true, false, false, true, true, true, false));
        assert!(!should_hide_cursor(false, true, false, false, false, true, true, true, false));
        assert!(!should_hide_cursor(false, true, true, false, false, true, true, true, true));
        // Pure keyboard/mouse user (no active gamepad): visible unless mouse aim is active.
        assert!(!should_hide_cursor(false, true, true, false, false, false, true, false, false));
        assert!(should_hide_cursor(true, true, true, false, false, false, true, false, false));
    }

    #[test]
    fn step_land_camera_zoom_steps_five_percent_clamps_and_avoids_drift() {
        // Scroll down (dy < 0) zooms out by +5%; scroll up (dy > 0) zooms in by -5%.
        let out = step_land_camera_zoom(1.0, -1.0);
        assert!((out - 1.05).abs() < 1e-6);
        let back = step_land_camera_zoom(out, 1.0);
        assert!((back - 1.0).abs() < 1e-6);

        // Zero dy and non-finite input remain safe.
        assert!((step_land_camera_zoom(1.25, 0.0) - 1.25).abs() < 1e-6);
        assert!((step_land_camera_zoom(f32::NAN, -1.0) - 1.05).abs() < 1e-6);

        // Repeated steps accumulate cleanly to max and min limits without drift.
        let mut cur = 1.0;
        for _ in 0..30 {
            cur = step_land_camera_zoom(cur, -1.0);
        }
        assert!((cur - kiu_common::LAND_CAMERA_DISTANCE_MAX).abs() < 1e-6);

        for _ in 0..40 {
            cur = step_land_camera_zoom(cur, 1.0);
        }
        assert!((cur - kiu_common::LAND_CAMERA_DISTANCE_MIN).abs() < 1e-6);
    }

    #[test]
    fn multiplayer_keeps_emulation_running_when_overlays_or_pause_are_open() {
        // Single-player: Esc menu, Settings, Options, and F1 pause all halt emulation.
        assert!(should_step_emulation(true, false, false, false, false, false, false));
        assert!(!should_step_emulation(true, true, false, false, false, false, false));
        assert!(!should_step_emulation(true, false, true, false, false, false, false));
        assert!(!should_step_emulation(true, false, false, true, false, false, false));
        assert!(!should_step_emulation(true, false, false, false, true, false, false));

        // Live multiplayer room: emulation keeps running (Minecraft-style) across overlays & F1.
        assert!(should_step_emulation(true, true, false, false, false, false, true));
        assert!(should_step_emulation(true, false, true, false, false, false, true));
        assert!(should_step_emulation(true, false, false, true, false, false, true));
        assert!(should_step_emulation(true, false, false, false, true, false, true));

        // Software keyboard or no running game still halts stepping.
        assert!(!should_step_emulation(false, false, false, false, false, false, true));
        assert!(!should_step_emulation(true, false, false, false, false, true, true));
    }

    #[test]
    fn advance_present_deadline_never_leaves_deadline_in_the_past() {
        let base = Instant::now();
        let iv = Duration::from_nanos(1_000_000_000 / 120); // 8.333 ms
        // Normal on-time present: advances by exactly one interval.
        let next = advance_present_deadline(base, base, base + Duration::from_millis(1), iv);
        assert_eq!(next, base + iv);
        assert!(next > base + Duration::from_millis(1));

        // Present delayed by 22 ms (e.g., slow even VBlank): must advance strictly past `now`
        // and keep >= `iv / 2` start-to-start spacing so the next tick never double-fires.
        let late_start = base + Duration::from_millis(21);
        let late_now = base + Duration::from_millis(22);
        let next_late = advance_present_deadline(base, late_start, late_now, iv);
        assert!(next_late > late_now, "deadline must be strictly past now");
        assert!(next_late >= late_start + iv / 2, "deadline must keep >= half-interval start-to-start spacing");
        assert!(next_late <= late_now + iv, "deadline must stay phase-locked within one interval");

        // Present delayed by 5 ms into an 8.33 ms interval (leaving only 3.33 ms to `base + iv`):
        // must push forward to >= `start + iv / 2` instead of triggering a 3.3 ms burst.
        let mid_start = base + Duration::from_millis(5);
        let mid_now = base + Duration::from_millis(6);
        let next_mid = advance_present_deadline(base, mid_start, mid_now, iv);
        assert!(next_mid >= mid_start + iv / 2, "delayed present must not cause a < iv/2 sawtooth");

        // 240 Hz (4.167 ms) with present taking P = 2.5 ms: start-to-start spacing keeps
        // exact phase lock at `prev + iv` (240.0 FPS) instead of drifting to 218 FPS.
        let iv_240 = Duration::from_nanos(1_000_000_000 / 240);
        let p_240 = Duration::from_micros(2500);
        let next_240 = advance_present_deadline(base, base, base + p_240, iv_240);
        assert_eq!(next_240, base + iv_240, "240 Hz present taking 2.5 ms must stay phase-locked at prev + iv");
    }

    #[test]
    fn coupled_60_present_target_prevents_late_between_from_being_crushed_by_real() {
        let start = Instant::now();
        // In non-blocking MAILBOX / FIFO_LATEST_READY (`waits == false`) while interpolating,
        // an odd-VBlank `real` frame (`showing_between == false`) following a late even-VBlank
        // `between` at +21 ms keeps >= 14 ms separation so `real` cannot crush `between`.
        let between_at = start + Duration::from_millis(21);
        let next_frame = start + FRAME_TIME * 2;
        let target = coupled_60_present_target(next_frame, Some(between_at), true, false, true, false);
        assert!(
            target.duration_since(between_at) >= Duration::from_millis(14),
            "MAILBOX interpolated real present must keep >= 14 ms spacing after a late between present"
        );
        // A slightly late `between` (+19 ms) absorbs its 2.3 ms overshoot inside the 33.43 ms
        // 2-VBlank pair (`19 + 14 = 33 ms <= 33.43 ms`) without ratcheting behind `next_frame`.
        let slightly_late_between = start + Duration::from_millis(19);
        let absorbed = coupled_60_present_target(next_frame, Some(slightly_late_between), true, false, true, false);
        assert_eq!(absorbed, next_frame, "slight even-VBlank overshoot must recover within the 2-VBlank pair");

        // On menus / non-interpolated frames (`interpolating == false`) and on even-VBlank
        // `between` presents (`showing_between == true`), never ratchet past `next_frame`.
        assert_eq!(
            coupled_60_present_target(next_frame, Some(between_at), true, false, false, false),
            next_frame,
            "non-interpolated menus must never stretch past next_frame"
        );
        assert_eq!(
            coupled_60_present_target(next_frame, Some(between_at), true, false, true, true),
            next_frame,
            "even-VBlank between present must not ratchet behind next_frame"
        );

        // In blocking FIFO (`waits == true`, e.g. 90 Hz Steam Deck OLED with P = 11 ms),
        // FIFO queues frames in order and never overwrites `between`, so `last_present`
        // must be ignored and `next_frame` returned directly (no 45 FPS lock).
        let fifo_last = next_frame - Duration::from_millis(5);
        let fifo_target = coupled_60_present_target(next_frame, Some(fifo_last), true, true, true, false);
        assert_eq!(fifo_target, next_frame, "FIFO (waits=true) must ignore last_present and return next_frame directly");
    }

    #[test]
    fn kiu_voice_volume_sync_scales_only_voice_category_and_restores_cleanly() {
        let mut mem = zakuro_core::memory::Memory::new(false, 0x0400_0000);
        mem.map(
            0x0010_0000,
            0x2000_0000,
            0x4000,
            zakuro_core::memory::Permission::RW,
            zakuro_core::memory::MemoryState::Private,
        );

        let sig_addr: u32 = 0x0010_0100;
        let sig_words: [u32; 8] = [
            0xEEB4_1AC8, 0xEEB0_9A60, 0xEEF1_FA10, 0x3A00_0003,
            0xEE11_0A10, 0xE350_05FE, 0xCEB0_8A61, 0xDEB0_8A41,
        ];
        for (i, w) in sig_words.iter().enumerate() {
            mem_write_u32(&mut mem, sig_addr + (i as u32) * 4, *w);
        }
        let ldr_addr = sig_addr + 32;
        mem_write_u32(&mut mem, ldr_addr, 0xE59F_4010);
        let ptr_addr: u32 = 0x0010_1000;
        mem_write_u32(&mut mem, ldr_addr + 8 + 0x10, ptr_addr);

        assert_eq!(find_kiu_sound_engine_ptr(&mut mem, 0x0010_0000, 0x1000), Some(ptr_addr));

        let engine: u32 = 0x0010_1200;
        let sentinel: u32 = 0x0010_1F00;
        let node_bgm: u32 = 0x0010_1800;
        let node_voice: u32 = 0x0010_1810;
        let entry_bgm: u32 = 0x0010_2000;
        let entry_voice: u32 = 0x0010_2400;
        let players_bgm: u32 = 0x0010_3000;
        let players_voice: u32 = 0x0010_3400;

        mem_write_u32(&mut mem, ptr_addr, engine);
        mem.write_bytes(engine + 232, &[1u8]);
        mem_write_u32(&mut mem, engine + 524, 0.8f32.to_bits());
        mem_write_u32(&mut mem, engine + 532, sentinel);
        mem_write_u32(&mut mem, engine + 536, node_bgm);

        mem_write_u32(&mut mem, node_bgm, entry_bgm);
        mem_write_u32(&mut mem, node_bgm + 4, node_voice);
        mem_write_u32(&mut mem, node_voice, entry_voice);
        mem_write_u32(&mut mem, node_voice + 4, 0);

        mem.write_bytes(entry_bgm + 22, &[0u8]);
        mem_write_u32(&mut mem, entry_bgm + 624, 1);
        mem_write_u32(&mut mem, entry_bgm + 628, players_bgm);
        mem_write_u32(&mut mem, players_bgm + 44, 0.8f32.to_bits());

        mem.write_bytes(entry_voice + 22, &[1u8]);
        mem_write_u32(&mut mem, entry_voice + 624, 2);
        mem_write_u32(&mut mem, entry_voice + 628, players_voice);
        mem_write_u32(&mut mem, players_voice + 44, 0.8f32.to_bits());
        mem_write_u32(&mut mem, players_voice + 72 + 44, 0.8f32.to_bits());

        let mut active = false;
        sync_kiu_voice_volume(&mut mem, ptr_addr, 1.5, &mut active);
        assert!(active);
        assert!((f32::from_bits(mem_read_u32(&mut mem, players_voice + 44)) - 1.2).abs() < 1e-5);
        assert!((f32::from_bits(mem_read_u32(&mut mem, players_voice + 72 + 44)) - 1.2).abs() < 1e-5);
        assert!((f32::from_bits(mem_read_u32(&mut mem, players_bgm + 44)) - 0.8).abs() < 1e-5);
        assert!((f32::from_bits(mem_read_u32(&mut mem, engine + 524)) - 0.8).abs() < 1e-5);

        sync_kiu_voice_volume(&mut mem, ptr_addr, 0.0, &mut active);
        assert_eq!(f32::from_bits(mem_read_u32(&mut mem, players_voice + 44)), 0.0);
        assert!((f32::from_bits(mem_read_u32(&mut mem, players_bgm + 44)) - 0.8).abs() < 1e-5);

        sync_kiu_voice_volume(&mut mem, ptr_addr, 1.0, &mut active);
        assert!(!active);
        assert!((f32::from_bits(mem_read_u32(&mut mem, players_voice + 44)) - 0.8).abs() < 1e-5);
    }

    #[test]
    fn prune_extra_save_states_discards_only_slots_outside_1_to_9() {
        let dir = std::env::temp_dir().join(format!("zakuro_prune_states_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in [
            "0.state",
            "1.state",
            "5.state",
            "9.state",
            "10.state",
            "25.state",
            "12.state.new",
            "notes.txt",
        ] {
            std::fs::write(dir.join(name), b"test").unwrap();
        }
        let removed = prune_extra_save_states_in_dir(&dir);
        assert_eq!(removed, 4);
        assert!(dir.join("1.state").exists());
        assert!(dir.join("5.state").exists());
        assert!(dir.join("9.state").exists());
        assert!(dir.join("notes.txt").exists());
        assert!(!dir.join("0.state").exists());
        assert!(!dir.join("10.state").exists());
        assert!(!dir.join("25.state").exists());
        assert!(!dir.join("12.state.new").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn interp_load_guard_ignores_single_hitch_and_pauses_on_sustained_overload() {
        let start = Instant::now();
        let mut guard = InterpLoadGuard::default();

        // Single shader-compile hitch (1 window of underruns, then clean) must never pause interp.
        assert_eq!(guard.record_sample(start, true, true, 1, Some(59.0)), None);
        assert_eq!(guard.record_sample(start + Duration::from_millis(500), true, true, 5, Some(40.0)), None);
        assert_eq!(guard.record_sample(start + Duration::from_secs(1), true, true, 0, Some(59.8)), None);
        assert!(!guard.is_throttled(start + Duration::from_secs(1)));

        // Sustained moderate overload (3 consecutive windows) pauses interpolation for 15 s.
        let t0 = start + Duration::from_secs(2);
        assert_eq!(guard.record_sample(t0, true, true, 2, Some(50.0)), None);
        assert_eq!(guard.record_sample(t0 + Duration::from_millis(500), true, true, 2, Some(50.0)), None);
        assert_eq!(guard.record_sample(t0 + Duration::from_secs(1), true, true, 2, Some(50.0)), Some(15));
        assert!(guard.is_throttled(t0 + Duration::from_secs(10)));

        // Cooldown expires after 15 s; immediate heavy relapse backs off to 45 s.
        let resume = t0 + Duration::from_secs(16);
        assert!(!guard.is_throttled(resume));
        assert_eq!(guard.record_sample(resume, true, true, 5, Some(38.0)), None);
        assert_eq!(guard.record_sample(resume + Duration::from_millis(500), true, true, 6, Some(35.0)), Some(45));
        assert!(guard.is_throttled(resume + Duration::from_secs(30)));

        // Resetting (e.g. user lowered internal resolution) clears cooldown and backoff immediately.
        guard.reset();
        assert!(!guard.is_throttled(resume + Duration::from_secs(30)));
        assert_eq!(guard.record_sample(resume + Duration::from_secs(31), true, true, 5, Some(38.0)), None);
        assert_eq!(guard.record_sample(resume + Duration::from_secs(32), true, true, 5, Some(38.0)), Some(15));
    }

    #[test]
    fn wants_gpu_interpolation_respects_fps_limit_and_native_60fps() {
        // 30 FPS never interpolates.
        for interp in [false, true] {
            for native_60 in [false, true] {
                assert!(!wants_gpu_interpolation(interp, FpsLimit::Fps30, native_60));
            }
        }

        // 60 FPS interpolates only when frame_interpolation is on AND native 60 Hz is inactive.
        assert!(!wants_gpu_interpolation(false, FpsLimit::Fps60, false));
        assert!(!wants_gpu_interpolation(false, FpsLimit::Fps60, true));
        assert!(wants_gpu_interpolation(true, FpsLimit::Fps60, false));
        assert!(!wants_gpu_interpolation(true, FpsLimit::Fps60, true));

        // >60 FPS limits always follow frame_interpolation regardless of native 60 Hz state.
        for limit in [
            FpsLimit::Fps90,
            FpsLimit::Fps120,
            FpsLimit::Fps144,
            FpsLimit::Fps165,
            FpsLimit::Fps240,
            FpsLimit::Uncapped,
        ] {
            assert!(!wants_gpu_interpolation(false, limit, false));
            assert!(!wants_gpu_interpolation(false, limit, true));
            assert!(wants_gpu_interpolation(true, limit, false));
            assert!(wants_gpu_interpolation(true, limit, true));
        }
    }
}

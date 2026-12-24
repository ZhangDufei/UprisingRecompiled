//! the emulated console, CPU, memory, HLE kernel, HLE services and GPU, and
//! the loop that drives them.

pub mod camera;
pub mod cheats;
pub mod scan;
pub mod enhancements;
pub mod cro;
pub mod download_play;
pub mod gpu_thread;
pub mod hints;
pub mod idle;
pub mod kernel;
pub mod loader;
#[cfg(not(target_os = "horizon"))]
pub mod lockstep;
pub mod memory;
pub mod mods;
pub mod replay;
pub mod room;
pub mod recompiled;
pub mod services;
pub mod state;

pub use zakuro_aot;

use std::collections::{BTreeMap, BTreeSet};

use zakuro_common::memory_map::*;
use zakuro_common::ConsoleModel;
use zakuro_cpu::{Cpu, Exit};
use zakuro_fs::Title;
use gpu_thread::Gx;
use zakuro_gpu::{Gpu, GpuMemory, Renderer, SoftwareRenderer};

use kernel::thread::{ThreadId, WaitResult, WaitSyscall, THREAD_EXIT_MAGIC};
use kernel::Kernel;
use memory::{Memory, MemoryState, Permission};
use services::hid::InputState;
use services::ServiceState;

/// Online infrastructure network target for `ac:u` and `frd:u`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnlineMode {
    #[default]
    Offline,
    Pretendo,
    Custom,
}

impl OnlineMode {
    pub fn is_online(self) -> bool {
        !matches!(self, OnlineMode::Offline)
    }
}

/// console settings the frontend can change.
#[derive(Clone)]
pub struct Config {
    pub model: ConsoleModel,
    pub new3ds: bool,
    /// 0 = Japan, 1 = USA, 2 = Europe.
    pub region: u8,
    pub language: u8,
    pub slider_3d: f32,
    /// a library 3dsrecomp built for the title, or a directory holding one
    /// named after its title id.
    pub recompiled: Option<std::path::PathBuf>,
    /// recompiled code linked into the program, which comes before a
    /// library.
    pub linked: Option<recompiled::Linked>,
    /// with no library given, run the one 3dsrecomp build installed for the
    /// title, if it did.
    pub find_recompiled: bool,
    /// compile ARMv6K -> AArch64 / x86_64 AOT code directly in memory at load
    /// time when running on a desktop host without a prebuilt library.
    pub compile_aot: bool,
    /// native override functions keyed by guest address for AOT execution.
    pub aot_overrides: Vec<(u32, zakuro_aot::OverrideFn)>,
    /// optional opaque game-specific state passed to AOT overrides.
    pub aot_plugin_state: Option<zakuro_aot::PluginState>,
    /// extra indirect-branch discovery hints passed to `zakuro_aot::compile_title`.
    pub aot_hints: Vec<u32>,
    /// where saves and dumped system files live, the working directory
    /// when there is none.
    pub data_dir: Option<std::path::PathBuf>,
    /// optional low-priority extra RomFS overlay directories (such as a
    /// toggleable Japanese voice pack) layered beneath normal user mods.
    pub extra_mod_dirs: Vec<std::path::PathBuf>,
    /// draw on the host's GPU through Vulkan, when there is one that can.
    pub hardware_renderer: bool,
    /// draw the pictures of the texture pack in the title's mods folder in
    /// place of its textures, which takes the host's GPU.
    pub texture_packs: bool,
    /// the title's update, an update's CIA, whose code and data it runs.
    pub update: Option<std::path::PathBuf>,
    /// the title's downloadable content, DLC CIAs.
    pub dlc: Vec<std::path::PathBuf>,
    /// the enhancements turned on, by name, for each title by its id.
    pub enhancements: std::collections::BTreeMap<u64, Vec<String>>,
    /// how many times the console's resolution the host's GPU draws at.
    pub resolution: u32,
    /// the Vulkan presenter's device, to draw on and show the screens
    /// straight from, when it can.
    pub device: Option<std::sync::Arc<zakuro_gpu::SharedDevice>>,
    /// the time the console's clock starts at, in milliseconds since 1900,
    /// the host's when none, a fixed one makes runs repeat exactly.
    pub clock: Option<u64>,
    /// draw a picture in between each two of a title that draws one every
    /// other refresh, see System::pace, when the host's GPU draws the 3D
    /// and shows the screens straight from its device.
    pub interpolate: bool,
    /// the console owner's name, up to ten characters, which titles show
    /// and local wireless tells others.
    pub username: String,
    /// the number that tells this console apart from others over local
    /// wireless, the configuration's block 0x00090000.
    pub console_id: u64,
    /// the game's Download Play child decrypted, which a host sends its
    /// guests. the one on a card is encrypted.
    pub dlp_child: Option<std::path::PathBuf>,
    /// what a Download Play child runs with, the host's address and the
    /// passphrase of its network, APT:GetWirelessRebootInfo's answer.
    pub wireless_reboot: Option<[u8; 16]>,
    /// the interpreter skips to the next event past loops that change
    /// nothing, see idle.
    pub skip_idle_loops: bool,
    /// run GPU command lists on a dedicated worker thread (`None` respects
    /// `ZAKURO_GPU_THREAD`, `Some` provides a default when env is unset).
    pub gpu_thread: Option<bool>,
    /// online network mode for `ac:u` / `frd:u` (`Offline`, `Pretendo`, `Custom`).
    pub online_mode: OnlineMode,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("model", &self.model)
            .field("new3ds", &self.new3ds)
            .field("region", &self.region)
            .field("language", &self.language)
            .field("slider_3d", &self.slider_3d)
            .field("recompiled", &self.recompiled)
            .field("linked", &self.linked)
            .field("find_recompiled", &self.find_recompiled)
            .field("compile_aot", &self.compile_aot)
            .field("aot_overrides_len", &self.aot_overrides.len())
            .field("aot_plugin_state", &self.aot_plugin_state.map(|s| s.0))
            .field("aot_hints_len", &self.aot_hints.len())
            .field("data_dir", &self.data_dir)
            .field("extra_mod_dirs", &self.extra_mod_dirs)
            .field("hardware_renderer", &self.hardware_renderer)
            .field("texture_packs", &self.texture_packs)
            .field("update", &self.update)
            .field("dlc", &self.dlc)
            .field("enhancements", &self.enhancements)
            .field("resolution", &self.resolution)
            .field("device", &self.device)
            .field("clock", &self.clock)
            .field("interpolate", &self.interpolate)
            .field("username", &self.username)
            .field("console_id", &self.console_id)
            .field("dlp_child", &self.dlp_child)
            .field("wireless_reboot", &self.wireless_reboot)
            .field("skip_idle_loops", &self.skip_idle_loops)
            .field("gpu_thread", &self.gpu_thread)
            .field("online_mode", &self.online_mode)
            .finish()
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            model: ConsoleModel::Old3ds,
            new3ds: false,
            region: services::cfg::REGION_USA,
            language: services::cfg::LANGUAGE_ENGLISH,
            slider_3d: 0.0,
            recompiled: None,
            linked: None,
            find_recompiled: false,
            compile_aot: false,
            aot_overrides: Vec::new(),
            aot_plugin_state: None,
            aot_hints: Vec::new(),
            data_dir: None,
            extra_mod_dirs: Vec::new(),
            hardware_renderer: false,
            texture_packs: true,
            update: None,
            dlc: Vec::new(),
            enhancements: std::collections::BTreeMap::new(),
            resolution: 1,
            device: None,
            clock: None,
            interpolate: false,
            username: "Zakuro".into(),
            console_id: 0x5A4B_0000_0000_0001,
            dlp_child: None,
            wireless_reboot: None,
            skip_idle_loops: true,
            gpu_thread: None,
            online_mode: OnlineMode::Offline,
        }
    }
}

/// how a frame of emulation ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameOutcome {
    /// a full frame's worth of cycles ran.
    Completed,
    /// the title called svcExitProcess.
    Exited,
    /// the title called svcBreak, or hit an instruction we do not have.
    Faulted,
}

/// a screen's picture as RGBA, and its width and height.
pub type Screen = (std::sync::Arc<Vec<u8>>, u32, u32);

/// frame interpolation's count of the refreshes, see System::pace.
struct Pacing {
    refreshes: u64,
    /// the refresh the top screen got its last new picture at, and that
    /// picture.
    new_at: u64,
    /// refreshes between the previous two pictures, so a single [3, 1] slip of
    /// a 30 fps title does not turn twins off for the normal gap == 2 frame
    /// right after it.
    last_gap: u64,
    /// most recently established steady flip cadence (`1` for 60 Hz, `2` for 30 Hz),
    /// updated whenever two consecutive flips share the same gap of 1 or 2 VBlanks.
    steady_gap: u64,
    /// true when the previous flip was a 30 Hz `[3, 1]` catch-up frame
    /// (`gap == 1 && prev_gap == 3 && steady_gap == 2`), allowing the immediately
    /// following normal `gap == 2` frame to recover replay without double-dropping.
    prev_was_catchup: bool,
    last: Option<zakuro_gpu::ScreenRef>,
    /// how the draws of the frame before it matched the frame before that.
    matches: Option<zakuro_gpu::Matches>,
    /// the screens show the pictures in between at this refresh, and the
    /// title's own at the next.
    between: bool,
    /// arbitrary-t replay tape is committed and ready for > 60 FPS presents.
    replay_ready: bool,
    /// number of VBlanks spanned by the currently committed replay tape (`1` for 60 Hz, `2` for 30 Hz).
    replay_span_vblanks: u8,
    /// incremented every time a new smooth replay tape commits.
    replay_epoch: u64,
    /// true for the duration of a present after `prepare_replay(t)` succeeded.
    replay_showing: bool,
    /// the refreshes that showed pictures in between so far.
    shown: u64,
}

impl Default for Pacing {
    fn default() -> Self {
        Pacing {
            refreshes: 0,
            new_at: 0,
            last_gap: 0,
            steady_gap: 0,
            prev_was_catchup: false,
            last: None,
            matches: None,
            between: false,
            replay_ready: false,
            replay_span_vblanks: 2,
            replay_epoch: 0,
            replay_showing: false,
            shown: 0,
        }
    }
}

pub struct System {
    pub cpu: Cpu,
    pub memory: Memory,
    pub kernel: Kernel,
    pub services: ServiceState,
    pub gpu: gpu_thread::GpuCell,
    pub renderer: Box<dyn Renderer>,
    pub title: Option<Title>,
    /// the title's downloadable content.
    pub dlc: Vec<zakuro_fs::Dlc>,
    /// the title's cheats, from its file in the data folder.
    pub cheats: Vec<cheats::Cheat>,
    pub config: Config,
    pub(crate) active_texture_pack_count: usize,

    pub exited: bool,
    pub broke: bool,
    /// everything the title wrote with svcOutputDebugString.
    pub debug_output: String,
    pub unimplemented_svcs: BTreeSet<u32>,
    pub services_seen: BTreeSet<String>,
    pub lcd_force_black: bool,
    /// the scaled picture each screen had at the last presentation, which
    /// goes up at the next, once the GPU had a frame's time to draw it.
    showing: [Option<zakuro_gpu::ScreenRef>; 3],
    /// counts the times guest memory could have changed under the screens:
    /// each frame run and each state loaded. a screen read from memory
    /// stays the same until it moves on.
    screen_epoch: u64,
    /// the last picture read from memory for each screen (top, bottom, right
    /// eye), with the epoch and framebuffer it was read at, so the many
    /// presentations between two frames share one read and one scaling.
    read_screens: [Option<(u64, (u32, u32, u32), Screen)>; 3],
    /// frame interpolation's count of the refreshes.
    pacing: Pacing,
    /// the dynamic module loader's state.
    pub cro: cro::CroManager,
    /// what the cameras see, from the frontend.
    pub camera: Option<Box<dyn camera::Camera>>,
    /// the room local wireless goes through, none with wireless off.
    pub room: Option<room::Link>,
    /// errors the title reported through err:f, newest last.
    pub fatal_errors: Vec<String>,
    /// undefined instructions we have seen, so the log stays readable.
    undefined_seen: BTreeMap<u32, u32>,
    /// branches into unmapped memory, keyed by target.
    pub prefetch_aborts: BTreeMap<u32, u32>,
    /// the last few instruction addresses, so a fault can say how it got there.
    history: [u32; HISTORY_LENGTH],
    history_index: usize,
    /// frames completed since boot.
    pub frames: u64,
    /// the console's clock at boot, in milliseconds since 1900.
    pub(crate) boot_clock: u64,
    /// cycle count at which the next end-of-frame work is due.
    next_frame_boundary: u64,
    /// cycle count at which the DSP next finishes an audio frame.
    next_audio_frame: u64,
    /// cycle count at which the scheduler is next forced to run.
    next_preempt: u64,

    /// sampling profiler, counts how often each thread was found at each PC.
    pub profile: Option<BTreeMap<(ThreadId, u32), u64>>,
    /// steps since the profiler last looked.
    profile_skip: u32,

    /// loops that change nothing, which the interpreter skips past.
    pub idle: idle::IdleLoops,

    /// code recompiled ahead of time, which runs instead of the interpreter
    /// wherever it has something.
    pub recompiled: Option<recompiled::Library>,
    /// where the title ran in the interpreter despite the library.
    pub hints: Option<hints::Hints>,
    /// instructions the interpreter ran for want of recompiled code, and
    /// the ones recompiled code ran, to see how much the library covers.
    pub interpreted_instructions: u64,
    /// when set, how often each PC ran in the interpreter (UprisingNX
    /// diagnostics: what the recompiled code leaves to it).
    pub interpreted_pcs: Option<std::collections::HashMap<u32, u64>>,
    pub recompiled_instructions: u64,
    /// recompiled instructions executed so far in the current video frame.
    frame_recompiled: u64,
    /// when each command list still on the GPU's thread was handed to it,
    /// in cycles, and at which frame, oldest first (see PACING).
    p3d_submits: std::collections::VecDeque<(u64, u64)>,

    /// Active dynamic button prompt glyph set applied to the mapped `SharedFont`.
    pub(crate) active_prompts: services::shared_font::PromptGlyphSet,
    /// Original `SharedFont` PUA glyph pixels/widths captured before first patch.
    pub(crate) prompt_backup: Option<services::shared_font::OriginalPromptBackup>,
    /// Whether the mapped `SharedFont` was generated by Zakuro (vs dumped `shared_font.bin`).
    pub(crate) shared_font_generated: bool,
    /// Active input device & bindings for Dolphin-style `dynamic_input_textures/`.
    pub(crate) dynamic_input_state: zakuro_gpu::pack::DynamicInputState,
}

/// UprisingNX diagnostics: whether a title drawing every other refresh does
/// so of its own accord. idle cycles are those every thread waited through,
/// the P3D ones how long after its command list the title heard it was
/// drawn, in emulated cycles, and how many it heard of after a frame
/// boundary it was handed over before. index: 0 idle cycles, 1 lists, 2
/// latency sum, 3 latency max, 4 lists late past a boundary.
pub static PACING: [std::sync::atomic::AtomicU64; 5] = [const { std::sync::atomic::AtomicU64::new(0) }; 5];

/// cycles in one frame of the screens, which refresh at 268111856 / 4481136,
/// about 59.83 Hz and not 60. a title that keeps time by frames runs that
/// much ahead of its sound otherwise, a rhythm game's notes drift off the
/// music over a song.
pub const CYCLES_PER_FRAME: u64 = 4_481_136;

/// cycles in one audio frame, 160 samples, each exactly 8192 cycles long
/// (the DSP's 32728 Hz is the CPU clock divided by 8192).
pub const CYCLES_PER_AUDIO_FRAME: u64 = 160 * 8192;
/// samples the DSP plays each second, one every 8192 cycles.
pub const AUDIO_SAMPLE_RATE: f64 = kernel::thread::CPU_CLOCK_HZ as f64 / 8192.0;

/// how often the scheduler is forced to run even if no thread yields.
pub const PREEMPT_INTERVAL: u64 = 8192;

/// how many instruction addresses are kept for fault reports.
const HISTORY_LENGTH: usize = 64;

/// what one call to [System::step] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepOutcome {
    Ran,
    Exited,
    Faulted,
}

/// how many times the title swapped the top screen to a new picture, the
/// pictures a player sees, counted for the frontends' frame rate.
pub static TOP_SWAPS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Whether an idle (no top-screen flip) refresh has exceeded the active replay
/// tape's VBlank span and must clear `replay_ready` / `replay_showing` so the
/// presenter does not linger at `t == 1.0`.
#[inline]
fn pace_idle_clears_replay(elapsed: u64, replay_span_vblanks: u8) -> bool {
    let span = u64::from(replay_span_vblanks.max(1));
    elapsed >= span
}

/// Whether an idle (no top-screen flip) refresh has waited long enough to tear
/// down twin rendering. After steady 30 fps (`last_gap == 2`), allow an isolated
/// 3-VBlank dip before disarming twins so the next `gap == 2` frame immediately
/// interpolates smoothly instead of suffering a second dropped frame.
#[inline]
fn pace_idle_disarms_twins(elapsed: u64, last_gap: u64) -> bool {
    let max_wait = if last_gap == 2 { 3 } else { 2 };
    elapsed > max_wait
}

/// Whether twin rendering should stay armed after a top-screen flip with spacing
/// `gap` following `prev_gap`. Preserves twins across a single isolated `gap == 3`
/// dip (`[2, 3, 2]`) or `[3, 1]` catch-up while disarming on sustained slowdowns
/// (`[3, 3, ...]`, `gap >= 4`). In arbitrary-`t` replay mode, also keeps twins
/// armed at steady 60 Hz (`gap == 1`) so 60 -> >60 FPS interpolation stays hot.
#[inline]
fn pace_keep_twins(gap: u64, prev_gap: u64, replay: bool) -> bool {
    if replay {
        gap == 1 || gap == 2 || (gap == 3 && prev_gap == 2)
    } else {
        gap == 2 || (gap == 3 && prev_gap == 2) || (gap == 1 && prev_gap == 3)
    }
}

/// Whether a flip with spacing `gap` following `prev_gap`, established
/// `steady_gap`, and `prev_was_catchup` is safe to commit as an arbitrary-`t`
/// replay tape.
#[inline]
fn pace_replay_gap_ok(gap: u64, prev_gap: u64, steady_gap: u64, prev_was_catchup: bool) -> bool {
    (gap == 1 && (prev_gap == 1 || steady_gap == 1))
        || (gap == 2 && (prev_gap == 2 || (steady_gap == 2 && (prev_gap == 3 || prev_was_catchup))))
}

impl System {
    pub fn new(config: Config) -> System {
        let boot_clock = config.clock.unwrap_or_else(memory::config::host_clock);
        let idle = idle::IdleLoops::new(config.skip_idle_loops);
        let app_bytes = 64 * 1024 * 1024;
        let mut services = ServiceState::default();
        if let Some(dir) = &config.data_dir {
            services.fs.user_dir = dir.join("user");
        }
        let threaded = std::env::var("ZAKURO_GPU_THREAD")
            .ok()
            .map(|v| v != "0")
            .or(config.gpu_thread)
            .unwrap_or(false);
        System {
            cpu: Cpu::new(),
            memory: Memory::new(config.new3ds, app_bytes),
            kernel: Kernel::new(0, memory::MemoryRegion::Application, linear_heap_base(0)),
            services,
            gpu: gpu_thread::GpuCell::new(Gpu::new(), threaded),
            renderer: Box::new(SoftwareRenderer::default()),
            title: None,
            dlc: Vec::new(),
            cheats: Vec::new(),
            config,
            active_texture_pack_count: 0,
            exited: false,
            broke: false,
            debug_output: String::new(),
            unimplemented_svcs: BTreeSet::new(),
            services_seen: BTreeSet::new(),
            lcd_force_black: false,
            showing: [None, None, None],
            screen_epoch: 0,
            read_screens: [None, None, None],
            pacing: Pacing::default(),
            cro: cro::CroManager::default(),
            camera: None,
            room: None,
            fatal_errors: Vec::new(),
            undefined_seen: BTreeMap::new(),
            prefetch_aborts: BTreeMap::new(),
            history: [0; HISTORY_LENGTH],
            history_index: 0,
            frames: 0,
            boot_clock,
            next_frame_boundary: CYCLES_PER_FRAME,
            next_audio_frame: CYCLES_PER_AUDIO_FRAME,
            next_preempt: PREEMPT_INTERVAL,
            profile: None,
            profile_skip: 0,
            idle,
            recompiled: None,
            hints: None,
            interpreted_instructions: 0,
            interpreted_pcs: None,
            recompiled_instructions: 0,
            frame_recompiled: 0,
            p3d_submits: Default::default(),
            active_prompts: services::shared_font::PromptGlyphSet::original_3ds(),
            prompt_backup: None,
            shared_font_generated: true,
            dynamic_input_state: zakuro_gpu::pack::DynamicInputState::default(),
        }
    }

    /// attaches a loaded AArch64 / x86_64 AOT image directly, checking it against
    /// guest memory first so any modded or patched functions run in the interpreter.
    pub fn set_aot(&mut self, aot: zakuro_aot::LoadedAot) {
        let mut library = recompiled::Library::from_aot(aot);
        if !self.config.aot_overrides.is_empty() || self.config.aot_plugin_state.is_some() {
            #[cfg(not(target_os = "horizon"))]
            if lockstep::is_enabled() {
                static WARNED: std::sync::Once = std::sync::Once::new();
                WARNED.call_once(|| {
                    log::warn!("lockstep verification enabled: skipping AOT native overrides in System::set_aot");
                });
            } else {
                library.set_aot_overrides(&self.config.aot_overrides, self.config.aot_plugin_state);
            }
            #[cfg(target_os = "horizon")]
            library.set_aot_overrides(&self.config.aot_overrides, self.config.aot_plugin_state);
        }
        let stale = library.check(&mut self.memory);
        if stale > 0 {
            log::warn!("{stale} functions changed since AOT compilation, they run in the interpreter");
        }
        log::info!("running {}", library.describe());
        self.recompiled = Some(library);
    }

    // -- process setup ------------------------------------------------------

    /// maps the page holding a thread's TLS block, if it is not mapped yet,
    /// and clears the block, which a thread that ended may have used.
    pub fn map_tls_page(&mut self, thread: ThreadId) {
        let tls = self.kernel.thread(thread).tls;
        let page = tls & !PAGE_MASK;
        if self.memory.mapping_at(page).is_some() {
            self.memory.write_bytes(tls, &[0; TLS_ENTRY_SIZE as usize]);
            return;
        }
        let Some(block) = self
            .memory
            .phys
            .allocate(memory::MemoryRegion::Base, PAGE_SIZE)
        else {
            log::error!("out of memory allocating a TLS page");
            return;
        };
        self.memory.map(
            page,
            block.addr,
            PAGE_SIZE,
            Permission::RW,
            MemoryState::Locked,
        );
        // TLS must start zeroed, the IPC command buffer lives in it.
        self.memory.zero_physical(block.addr, PAGE_SIZE);
    }

    // -- the run loop -------------------------------------------------------

    /// runs one frame's worth of emulation.
    pub fn run_frame(&mut self) -> FrameOutcome {
        self.screen_epoch += 1;
        // HID samples its inputs on its own, whether or not anyone pressed
        // anything
        let input = self.services.hid.input;
        self.idle_interrupted(false);
        services::hid::update(self, input);
        cheats::run(self);
        scan::tick(self);
        // run up to the boundary step() would end the frame at, and end it
        // here, once, instead of again when the next frame's first step
        // finds the boundary passed
        let deadline = self.next_frame_boundary;
        self.frame_recompiled = 0;
        while self.cpu.cycles < deadline {
            match self.step(Some(deadline)) {
                StepOutcome::Ran => {}
                StepOutcome::Exited => return FrameOutcome::Exited,
                StepOutcome::Faulted => return FrameOutcome::Faulted,
            }
        }
        self.next_frame_boundary = self.cpu.cycles + CYCLES_PER_FRAME;
        self.end_frame();
        FrameOutcome::Completed
    }

    /// advances the machine by one instruction, doing whatever scheduling is
    /// due first.
    pub fn step(&mut self, deadline: Option<u64>) -> StepOutcome {
        if self.exited {
            return StepOutcome::Exited;
        }
        if self.broke {
            return StepOutcome::Faulted;
        }

        // what the GPU's thread finished since, the title hears of now
        self.raise_gpu_interrupts();

        // fire the end-of-frame work on schedule even when a tool is stepping,
        // or a title waiting on vertical blank would never be woken.
        if self.cpu.cycles >= self.next_frame_boundary {
            self.next_frame_boundary = self.cpu.cycles + CYCLES_PER_FRAME;
            self.end_frame();
        }
        if self.cpu.cycles >= self.next_audio_frame {
            self.next_audio_frame = self.cpu.cycles + CYCLES_PER_AUDIO_FRAME;
            self.audio_frame();
        }

        if self.kernel.reschedule_pending || self.kernel.current_thread.is_none() {
            self.kernel.reschedule_pending = false;
            let tick = self.cpu.cycles;
            if self.kernel.schedule(&mut self.cpu, tick) {
                self.idle_interrupted(true);
            }
            // a thread released here that keeps the core gets its result
            // too, before it runs on, not over whatever it does next
            self.apply_wait_result();
        }

        if self.kernel.current_thread.is_none() {
            // everything is blocked. when it waits for the GPU, which has
            // an interrupt to give, time does not go on while it draws
            if self.gpu.busy() || self.gpu.has_done() {
                self.gpu.wait_done();
                self.raise_gpu_interrupts();
                self.kernel.reschedule_pending = true;
                return StepOutcome::Ran;
            }
            let mut limit = deadline.unwrap_or(self.cpu.cycles + CYCLES_PER_FRAME);
            // an audio thread waits on the DSP's interrupt, and UDS ticks on
            // the audio-frame cadence to service beacons, scans, joins, and
            // room packets even when DSP is idle.
            if self.services.dsp.running
                || self.services.uds.is_initialized()
                || self.services.soc.has_pending_ops()
            {
                limit = limit.min(self.next_audio_frame);
            }
            let before = self.cpu.cycles;
            match self.kernel.next_event() {
                Some(tick) if tick > self.cpu.cycles => self.cpu.cycles = tick.min(limit),
                _ => self.cpu.cycles = limit,
            }
            PACING[0].fetch_add(self.cpu.cycles.saturating_sub(before), std::sync::atomic::Ordering::Relaxed);
            self.kernel.reschedule_pending = true;
            return StepOutcome::Ran;
        }

        // a thread whose entry point returned branches to this address.
        if self.cpu.regs[15] == THREAD_EXIT_MAGIC {
            if let Some(id) = self.kernel.current_thread {
                self.kernel.end_thread(id);
            }
            return StepOutcome::Ran;
        }

        // a branch through an uninitialized function pointer lands on the null
        // page, whose zero words decode as harmless no-ops.
        let pc = self.cpu.regs[15];
        if !self.memory.is_executable(pc) {
            let count = self.prefetch_aborts.entry(pc).or_insert(0);
            *count += 1;
            if *count == 1 {
                let thread = self
                    .kernel
                    .current()
                    .map_or("?".to_owned(), |t| t.name.clone());
                log::error!(
                    "prefetch abort: {thread} branched to unmapped 0x{pc:08X} from 0x{:08X}",
                    self.cpu.regs[14]
                );
                log::error!("{:?}", self.cpu);
                log::error!("the instructions leading here were:");
                let recent = self.recent_instructions();
                for &entry in recent.iter().rev().take(8).rev() {
                    let address = entry & !1;
                    let mut bytes = [0u8; 8];
                    self.memory.read_bytes(address & !3, &mut bytes);
                    log::error!(
                        "  0x{address:08X} {} [{:02X?}]",
                        if entry & 1 != 0 { "T" } else { "A" },
                        bytes
                    );
                }
                self.fatal_errors.push(format!(
                    "branch to unmapped 0x{pc:08X} (lr 0x{:08X})",
                    self.cpu.regs[14]
                ));
            }
            // stop the thread rather than the machine, the rest of the title
            // may still make progress, and the report says what happened.
            if let Some(id) = self.kernel.current_thread {
                self.kernel.end_thread(id);
            }
            return StepOutcome::Ran;
        }

        self.history[self.history_index] = pc | self.cpu.cpsr.thumb as u32;
        self.history_index = (self.history_index + 1) % HISTORY_LENGTH;

        if self.profile.is_some() {
            self.sample();
        }

        // timed only when it enters recompiled code: four clock reads per
        // interpreted instruction cost more than the instruction, and on
        // Horizon clock_gettime is no vDSO read (UprisingNX)
        let enters = self.recompiled.as_ref().is_some_and(|library| library.has_code(pc | self.cpu.cpsr.thumb as u32));
        let recompiled = if !enters {
            None
        } else {
            let started = std::time::Instant::now();
            let (instructions, cycles) = (self.recompiled_instructions, self.cpu.cycles);
            let ran = self.run_recompiled(deadline);
            let elapsed = started.elapsed();
            zakuro_gpu::stats::RECOMPILED.fetch_add(elapsed.as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
            // one call that long is a frame the player feels, and where
            let took = elapsed.as_secs_f64() * 1000.0;
            if took >= 20.0 {
                let thread = self.kernel.current().map_or_else(String::new, |t| format!("{} (priority {}, core {})", t.name, t.priority, t.processor_id));
                let (instructions, cycles) = (self.recompiled_instructions - instructions, self.cpu.cycles - cycles);
                log::warn!(
                    target: "zakuro_core::slow",
                    "recompiled code from {pc:08X} ran {took:.0} ms, to {:08X}, on {thread}, {instructions} instructions, {cycles} cycles, {:.0} MIPS",
                    self.cpu.regs[15],
                    instructions as f64 / took / 1000.0
                );
            }
            ran
        };
        let exit = match recompiled {
            Some(exit) => {
                let resumes = self.cpu.regs[15];
                self.note_stuck(resumes);
                // its writes do not go through the log a watch keeps
                self.idle_interrupted(false);
                if let Some(hints) = &mut self.hints {
                    hints.library_ran();
                }
                exit
            }
            None => {
                // a thread polling in a loop that changes nothing waits for
                // the next event, as it would on a console spinning freely
                if let Some(until) = self.idle.due(self.cpu.cycles).then(|| self.idle_until(deadline)).flatten() {
                    self.cpu.cycles = until;
                    self.kernel.reschedule_pending = true;
                    return StepOutcome::Ran;
                }
                self.interpreted_instructions += 1;
                self.note_stuck(pc);
                let thumb = self.cpu.cpsr.thumb;
                if let Some(pcs) = &mut self.interpreted_pcs {
                    *pcs.entry(pc | thumb as u32).or_insert(0) += 1;
                }
                if let (Some(hints), Some(library)) = (&mut self.hints, &self.recompiled) {
                    if !library.has_code(pc | thumb as u32) {
                        hints.interpreted(pc, thumb);
                    }
                }
                let gpu = &mut self.gpu as *mut gpu_thread::GpuCell as *mut ();
                let linear_base = self.kernel.linear_base;
                // SAFETY: the GPU stays where it is, and nothing but the CPU's
                // reads and writes follow the pointer, until the step is over
                unsafe { self.memory.set_gpu_sync(memory::GpuSync { gpu, linear_base, sync: sync_for_cpu, sync_write: sync_for_cpu_write, wait: wait_for_gpu }) };
                let exit = self.cpu.step(&mut self.memory);
                self.memory.clear_gpu_sync();
                exit
            }
        };
        if exit.is_some() {
            self.idle_interrupted(true);
        }
        match exit {
            None => {}
            Some(Exit::Supervisor(number)) => {
                let _timer = zakuro_gpu::stats::time(&zakuro_gpu::stats::SERVICES);
                // ARM11 clears the local exclusive monitor on exception entry/return.
                self.cpu.exclusive_addr = None;
                kernel::svc::dispatch(self, number)
            }
            Some(Exit::Undefined { pc, opcode }) => {
                let count = self.undefined_seen.entry(pc).or_insert(0);
                *count += 1;
                if *count == 1 {
                    log::error!("undefined instruction 0x{opcode:08X} at 0x{pc:08X}");
                    log::error!("{:?}", self.cpu);
                }
                // skip it and keep going, one bad decode should not end the
                // session while the CPU is still being filled in.
                let step = if self.cpu.cpsr.thumb { 2 } else { 4 };
                self.cpu.regs[15] = pc.wrapping_add(step);
            }
            Some(Exit::Breakpoint { pc, imm }) => {
                log::warn!("bkpt #{imm} at 0x{pc:08X}");
                let step = if self.cpu.cpsr.thumb { 2 } else { 4 };
                self.cpu.regs[15] = pc.wrapping_add(step);
            }
            Some(Exit::Halted) => {
                self.cpu.resume();
                self.kernel.reschedule_pending = true;
            }
            Some(Exit::Timeout) => {}
        }
        let _ = pc;

        // give the scheduler a chance on a regular cadence so that a thread
        // which never makes a syscall cannot monopolise the core.
        if self.cpu.cycles >= self.next_preempt {
            self.next_preempt = self.cpu.cycles + PREEMPT_INTERVAL;
            self.kernel.reschedule_pending = true;
        }

        if self.exited {
            StepOutcome::Exited
        } else if self.broke {
            StepOutcome::Faulted
        } else {
            StepOutcome::Ran
        }
    }

    /// runs recompiled code from the pc up to the next thing the scheduler
    /// has to look at, when the library has code there. what it returns
    /// stands in for what one interpreted step would.
    fn run_recompiled(&mut self, deadline: Option<u64>) -> Option<Option<Exit>> {
        let library = self.recompiled.as_ref()?;
        if !library.has_code(self.cpu.regs[15] | self.cpu.cpsr.thumb as u32) {
            return None;
        }
        let mut limit = self.next_frame_boundary.min(self.next_audio_frame);
        // a thread or a timer due wants the scheduler at its tick, a run
        // that reached it has it look first
        let event = self.kernel.next_event();
        if let Some(tick) = event {
            if tick <= self.cpu.cycles {
                self.kernel.reschedule_pending = true;
                return Some(None);
            }
            limit = limit.min(tick);
        }
        // a stop for the scheduler unwinds every guest call the code is in,
        // which the host then enters again one at a time. it only changes
        // anything when another thread can run
        if self.kernel.others_runnable() {
            limit = limit.min(self.next_preempt);
        }
        if let Some(deadline) = deadline {
            limit = limit.min(deadline);
        }
        let budget = limit.saturating_sub(self.cpu.cycles).max(1);
        // Once the frame's main UI/gameplay threads have executed 750,000
        // instructions and blocked on VBlank, any remaining runnable thread
        // burning the rest of the 4.48M-cycle refresh is a background
        // archive-decompression / asset loader loop (e.g. Fiend's Cauldron
        // Bet menu). Charge memory-bound ARM11 CPI (8 cycles/instruction)
        // past 750,000 instructions in a single refresh so a 16.67 ms video
        // frame never executes 4.48M recompiled instructions (~55 ms).
        // How to Play's moflex videos need ~1.5M instructions a refresh to
        // decode (3M a picture at 30 fps): at 750k the decoder fell behind
        // and the player stalled for good, so the bar is 2M.
        // ZAKURO_FAST_FRAME=<instructions>, 0 turns the slowdown off
        static FAST_FRAME: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
        let fast_frame_instructions = *FAST_FRAME.get_or_init(|| {
            std::env::var("ZAKURO_FAST_FRAME").ok().and_then(|v| v.parse().ok()).unwrap_or(2_000_000)
        });
        let fast_frame_instructions = if fast_frame_instructions == 0 { u64::MAX } else { fast_frame_instructions };
        const BACKGROUND_CPI: u64 = 8;
        let (step_budget, cpi_extra) = if self.frame_recompiled < fast_frame_instructions {
            let fast_left = fast_frame_instructions - self.frame_recompiled;
            (budget.min(fast_left).max(1), 0)
        } else {
            ((budget / BACKGROUND_CPI).max(1), BACKGROUND_CPI - 1)
        };
        // a read of the CPU from where the GPU drew has that come down
        // first, with nothing else holding the GPU until the run is over
        let gpu = &mut self.gpu as *mut gpu_thread::GpuCell as *mut ();
        let linear_base = self.kernel.linear_base;
        // SAFETY: as in step, until the run is over
        unsafe { self.memory.set_gpu_sync(memory::GpuSync { gpu, linear_base, sync: sync_for_cpu, sync_write: sync_for_cpu_write, wait: wait_for_gpu }) };
        let (ran, stop) = library.run(&mut self.cpu, &mut self.memory, step_budget);
        self.memory.clear_gpu_sync();
        self.recompiled_instructions += ran;
        self.frame_recompiled += ran;
        if cpi_extra > 0 && ran > 0 {
            self.cpu.cycles = (self.cpu.cycles + ran * cpi_extra).min(limit);
        }
        if event.is_some_and(|tick| self.cpu.cycles >= tick) {
            self.kernel.reschedule_pending = true;
        }
        if ran == 0 && matches!(stop, recompiled::Stop::Left) {
            // not enough budget left for a whole block
            if let Some(hints) = &mut self.hints {
                hints.library_declined();
            }
            return None;
        }
        Some(match stop {
            recompiled::Stop::Svc(number) => Some(Exit::Supervisor(number)),
            recompiled::Stop::Exit(exit) => Some(exit),
            recompiled::Stop::Left => None,
        })
    }

    /// the instruction addresses executed most recently, oldest first.
    pub fn recent_instructions(&self) -> Vec<u32> {
        let mut out = Vec::with_capacity(HISTORY_LENGTH);
        for offset in 0..HISTORY_LENGTH {
            let entry = self.history[(self.history_index + offset) % HISTORY_LENGTH];
            if entry != 0 {
                out.push(entry);
            }
        }
        out
    }

    /// starts collecting PC samples.
    pub fn enable_profiler(&mut self) {
        self.profile = Some(BTreeMap::new());
    }

    /// the hottest sampled locations, most frequent first.
    pub fn hot_spots(&self, count: usize) -> Vec<(String, u32, u64)> {
        let Some(profile) = &self.profile else {
            return Vec::new();
        };
        let mut entries: Vec<(String, u32, u64)> =
            profile.iter().map(|(&(thread, pc), &hits)| (self.thread_name(thread), pc, hits)).collect();
        entries.sort_by_key(|&(_, _, hits)| std::cmp::Reverse(hits));
        entries.truncate(count);
        entries
    }

    /// how many samples found each thread running, most first.
    pub fn profiled_threads(&self) -> Vec<(String, u64)> {
        let Some(profile) = &self.profile else {
            return Vec::new();
        };
        let mut threads: BTreeMap<ThreadId, u64> = BTreeMap::new();
        for (&(thread, _), &hits) in profile {
            *threads.entry(thread).or_insert(0) += hits;
        }
        let mut threads: Vec<(String, u64)> = threads.into_iter().map(|(thread, hits)| (self.thread_name(thread), hits)).collect();
        threads.sort_by_key(|&(_, hits)| std::cmp::Reverse(hits));
        threads
    }

    fn thread_name(&self, id: ThreadId) -> String {
        self.kernel.threads.get(id as usize).map_or_else(|| format!("thread {id}"), |thread| thread.name.clone())
    }

    fn sample(&mut self) {
        // one step in so many, a prime so it does not beat in step with a
        // loop, keeps a profile from slowing the run down
        self.profile_skip = self.profile_skip.wrapping_add(1);
        if !self.profile_skip.is_multiple_of(61) {
            return;
        }
        let Some(id) = self.kernel.current_thread else {
            return;
        };
        let pc = self.cpu.regs[15];
        if let Some(profile) = &mut self.profile {
            *profile.entry((id, pc)).or_insert(0) += 1;
        }
    }

    /// writes back the result registers of a syscall that had blocked.
    fn apply_wait_result(&mut self) {
        let Some(id) = self.kernel.current_thread else {
            return;
        };
        let thread = self.kernel.thread_mut(id);
        let (Some(result), Some(syscall)) = (thread.wait_result.take(), thread.wait_syscall.take())
        else {
            return;
        };

        match (syscall, result) {
            (WaitSyscall::WaitSynchronization1, WaitResult::Signaled(_)) => {
                self.cpu.regs[0] = 0;
            }
            (WaitSyscall::WaitSynchronizationN, WaitResult::Signaled(index)) => {
                self.cpu.regs[0] = 0;
                self.cpu.regs[1] = index as u32;
            }
            (WaitSyscall::ArbitrateAddress, WaitResult::Signaled(_)) => {
                self.cpu.regs[0] = 0;
            }
            (_, WaitResult::TimedOut) => {
                self.cpu.regs[0] = zakuro_common::result::errors::TIMEOUT.0;
            }
            (WaitSyscall::SleepThread, _) => {
                self.cpu.regs[0] = 0;
            }
            (WaitSyscall::SendSyncRequest, _) => {
                self.cpu.regs[0] = 0;
            }
        }
    }

    /// everything that happens between frames, vertical blank, input, clock.
    fn end_frame(&mut self) {
        let _timer = zakuro_gpu::stats::time(&zakuro_gpu::stats::FRAME_END);
        self.cpu.exclusive_addr = None;
        self.idle_interrupted(false);
        self.frames += 1;
        if self.frames.is_multiple_of(hints::SAVE_EVERY) {
            if let Some(hints) = &mut self.hints {
                hints.save();
            }
        }

        // refresh the kernel's shared page so the guest's clock advances.
        let tick = self.cpu.cycles;
        memory::config::update_datetime(self.memory.phys.shared_page_mut(), self.boot_clock, tick);

        // gather the timers again, without the ones closed since. they fire
        // when the scheduler gets to their tick
        self.kernel.timers.clear();
        for (id, object) in self.kernel.objects.iter() {
            if let kernel::object::KObject::Timer(_) = object {
                self.kernel.timers.push(id);
            }
        }

        self.services.y2r.tick_frame();
        self.queue_gx(Gx::EndFrame, None);

        // pick up any buffer swap the game queued directly in GSP shared
        // memory before the LCDs latch whatever is currently configured, close
        // out interpolation pacing for the refreshed frame, and only then let
        // any command ring held for the next refresh run.
        services::gsp::refresh_framebuffers(self);
        if self.gpu.interpolating() {
            self.pace();
        }
        services::gsp::release_held(self);

        // both LCDs finish scanning out, in that order.
        services::gsp::signal_interrupt(self, services::gsp::InterruptId::Pdc0);
        services::gsp::signal_interrupt(self, services::gsp::InterruptId::Pdc1);

    }

    /// frame interpolation at a refresh. while a title sets a new picture
    /// every other refresh, the GPU draws the picture in between along with
    /// each, from the frame before's draws and this one's, see zakuro_gpu's
    /// interpolation. it goes up at the refresh the title set the picture
    /// at, and the title's own at the next, a refresh late, so the two take
    /// a refresh each. a title at the full rate, or slower, shows its own
    /// at once, and draws nothing in between.
    fn pace(&mut self) {
        let replay = self.gpu.interpolation_replay_enabled();
        let pacing = &mut self.pacing;
        pacing.refreshes += 1;
        pacing.between = false;
        let top = self.screen_ref(zakuro_common::Screen::Top, false);
        let pacing = &mut self.pacing;
        if top.is_none() || top == pacing.last {
            let elapsed = pacing.refreshes - pacing.new_at;
            if pace_idle_clears_replay(elapsed, pacing.replay_span_vblanks) {
                // the title slowed down or stopped, the pictures in between
                // of its next frame would be shown too late
                pacing.replay_ready = false;
                pacing.replay_showing = false;
            }
            if elapsed > 2 && pace_idle_disarms_twins(elapsed, pacing.last_gap) {
                pacing.steady_gap = 0;
                pacing.prev_was_catchup = false;
                self.gpu.set_twins(false);
            }
            return;
        }
        let gap = pacing.refreshes - pacing.new_at;
        let prev_gap = std::mem::replace(&mut pacing.last_gap, gap);
        let prev_was_catchup = pacing.prev_was_catchup;
        if gap == prev_gap && (gap == 1 || gap == 2) {
            pacing.steady_gap = gap;
        }
        let steady_gap = pacing.steady_gap;
        pacing.prev_was_catchup = gap == 1 && prev_gap == 3 && steady_gap == 2;
        pacing.new_at = pacing.refreshes;
        pacing.last = top;
        let matches = self.gpu.frame_done();
        let keep_twins = pace_keep_twins(gap, prev_gap, replay);
        if !keep_twins {
            self.pacing.steady_gap = 0;
            self.pacing.prev_was_catchup = false;
        }
        if replay {
            let gap_ok = pace_replay_gap_ok(gap, prev_gap, steady_gap, prev_was_catchup);
            let smooth = gap_ok && matches.is_some_and(|matches| matches.smooth());
            let committed = smooth && self.gpu.commit_replay_frame();
            if !committed {
                self.gpu.discard_replay_frame();
            }
            let pacing = &mut self.pacing;
            pacing.matches = matches;
            pacing.replay_ready = committed;
            if committed {
                pacing.replay_span_vblanks = gap as u8;
                pacing.replay_epoch = pacing.replay_epoch.wrapping_add(1);
                pacing.shown += 1;
            } else {
                pacing.replay_showing = false;
            }
            self.gpu.set_twins(keep_twins);
        } else {
            let smooth = gap == 2 && matches.is_some_and(|matches| matches.smooth());
            let pacing = &mut self.pacing;
            pacing.matches = matches;
            pacing.replay_ready = false;
            pacing.replay_showing = false;
            pacing.between = smooth;
            pacing.shown += pacing.between as u64;
            // the next frame is drawn in between too while the title keeps to
            // every other refresh, or right after a single [3, 1] catch-up so the
            // normal gap == 2 frame after it is not left without twins.
            self.gpu.set_twins(keep_twins);
        }
    }

    /// draws a picture in between each two of the title's own from now on,
    /// when it draws one every other refresh, see pace, or stops. it says
    /// whether it does, it takes the host's GPU showing the screens.
    pub fn set_interpolation(&mut self, on: bool) -> bool {
        self.pacing = Pacing::default();
        let on = self.gpu.set_interpolation(on);
        let active = self.gpu.interpolates();
        self.gpu.set_interpolating(active);
        if !active {
            self.gpu.set_interpolation_replay_cached(false);
        }
        on
    }

    /// enables or disables arbitrary-t (> 60 FPS) twin replay interpolation.
    pub fn set_interpolation_replay(&mut self, on: bool) {
        let want = on && self.gpu.interpolating();
        if self.gpu.interpolation_replay_enabled() != want {
            self.pacing.replay_ready = false;
            self.pacing.replay_showing = false;
            self.gpu.set_interpolation_replay(on);
            let active = self.gpu.interpolation_replay();
            self.gpu.set_interpolation_replay_cached(active);
        }
    }

    /// whether an arbitrary-t interpolated replay frame is ready to render.
    pub fn replay_ready(&self) -> bool {
        self.pacing.replay_ready
    }

    /// monotonically incremented each time a new smooth replay tape commits.
    pub fn replay_epoch(&self) -> u64 {
        self.pacing.replay_epoch
    }

    /// number of VBlanks spanned by the active replay tape (`1` for 60 Hz, `2` for 30 Hz).
    pub fn replay_span_vblanks(&self) -> u8 {
        self.pacing.replay_span_vblanks.max(1)
    }

    /// renders the active 30 Hz frame's replay tape at fraction `t` (`0.0..=1.0`)
    /// so the subsequent `gpu_screen` / `gpu_right_eye` calls return it.
    pub fn prepare_replay(&mut self, t: f32) -> bool {
        let ok = self.pacing.replay_ready && self.gpu.replay_between(t);
        self.pacing.replay_showing = ok;
        ok
    }

    /// ensures subsequent `gpu_screen` calls use normal non-replayed frames.
    pub fn clear_replay_showing(&mut self) {
        self.pacing.replay_showing = false;
    }

    /// resets frame interpolation pacing and draw-matching state across a scene
    /// or layout transition without turning interpolation off permanently.
    pub fn reset_interpolation(&mut self) {
        self.pacing = Pacing::default();
        self.gpu.reset_interpolation();
    }

    /// how the draws of the last frame matched the frame before's, for frame
    /// interpolation.
    pub fn interpolation_matches(&self) -> Option<zakuro_gpu::Matches> {
        self.pacing.matches
    }

    /// whether the screens show the pictures in between at this refresh.
    pub fn shows_between(&self) -> bool {
        self.pacing.between
    }

    /// the DSP finishing an audio frame, it plays its voices one frame on and
    /// interrupts the title, whose sound library does one update per interrupt.
    fn audio_frame(&mut self) {
        let _timer = zakuro_gpu::stats::time(&zakuro_gpu::stats::AUDIO);
        self.cpu.exclusive_addr = None;
        self.idle_interrupted(false);
        // the whole opening froze until this ran every 4.9 ms. goddamn audio timing
        if self.services.dsp.running {
            services::dsp::advance(self);
            services::dsp::signal_semaphore(self);
        }
        // the devices that report at a rate a title sets, which this is
        // fine enough for
        services::ir_rst::tick(self);
        services::ir::tick(self);
        services::cam::tick(self);
        services::uds::tick(self);
        services::dlp::tick(self);
        services::soc::tick(self);
    }

    /// the stereo samples the console played since the last call, at
    /// AUDIO_SAMPLE_RATE.
    pub fn take_audio(&mut self) -> Vec<[i16; 2]> {
        std::mem::take(&mut self.services.dsp.output)
    }

    /// what the software keyboard asks for, while a title waits on it.
    pub fn keyboard_request(&self) -> Option<&services::keyboard::Request> {
        services::keyboard::request(self)
    }

    /// closes the software keyboard with the text typed and the button
    /// pressed, zero being the leftmost and the last one confirming.
    pub fn answer_keyboard(&mut self, text: &str, button: usize) {
        services::keyboard::answer(self, text, button);
    }

    /// what the buttons, circle pad and touch screen are doing, which HID
    /// reports from the next frame on.
    pub fn set_input(&mut self, input: InputState) {
        self.services.hid.input = input;
    }

    // -- GPU plumbing -------------------------------------------------------

    pub fn gpu_read_register(&mut self, offset: u32) -> u32 {
        self.gpu.read_external(offset)
    }

    pub fn gpu_write_register(&mut self, offset: u32, value: u32) {
        self.queue_gx(Gx::Register { offset, value }, None);
    }

    /// Queues KIU Together menu/HUD state in-band on the GPU command stream so
    /// threaded GPU execution always applies each frame's exact snapshot.
    pub fn set_together_state(&mut self, menu_active: bool, hud_active: bool, sub: u8, dialog_active: bool) {
        self.queue_gx(Gx::SetTogetherState { menu_active, hud_active, sub, dialog_active }, None);
    }

    pub fn set_framebuffer(
        &mut self,
        screen: u32,
        active: u32,
        left: u32,
        right: u32,
        stride: u32,
        format: u32,
    ) {
        if screen == 0 {
            TOP_SWAPS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        self.queue_gx(Gx::Framebuffer { screen, active, left, right, stride, format }, None);
    }

    /// has the GPU do something, after what it was asked before. with the
    /// GPU on a thread, the interrupt comes when it is done, else at once.
    pub(crate) fn queue_gx(&mut self, gx: Gx, interrupt: Option<services::gsp::InterruptId>) {
        let job = gpu_thread::Job {
            gx,
            interrupt,
            memory: &mut self.memory,
            renderer: self.renderer.as_mut(),
            linear_base: self.kernel.linear_base,
        };
        if let Some(interrupt) = self.gpu.submit(job) {
            // flush any interrupts finished on the GPU thread while waiting
            // for idle so synchronous jobs never overtake earlier P3D/PPF ones.
            self.raise_gpu_interrupts();
            services::gsp::signal_interrupt(self, interrupt);
        }
    }

    /// what each of the title's threads is doing, and for a wait what it
    /// waits on, for a log when the title goes quiet.
    pub fn debug_threads(&self) -> Vec<String> {
        let gsp = self.services.gsp.interrupt_event_object;
        let mut lines = vec![format!(
            "cycles {} next frame {} reschedule pending {} current {:?} gsp interrupt event {:?}",
            self.cpu.cycles, self.next_frame_boundary, self.kernel.reschedule_pending, self.kernel.current_thread, gsp
        )];
        lines.extend(self.kernel
            .threads
            .iter()
            .filter(|thread| thread.status != kernel::thread::ThreadStatus::Dormant)
            .map(|thread| {
                let waits: Vec<String> = thread
                    .wait_objects
                    .iter()
                    .map(|&object| match self.kernel.objects.get(object) {
                        Some(kernel::object::KObject::Event(event)) => format!("event {object:?} signaled {} {:?}", event.signaled, event.reset_type),
                        Some(other) => format!("{} {object:?}", other.type_name()),
                        None => format!("gone {object:?}"),
                    })
                    .collect();
                let current = if self.kernel.current_thread == Some(thread.id) { " <- running" } else { "" };
                format!("{:?} {:?} {:?} pc {:08X} lr {:08X} r0 {:08X} arbiter {:08X?} prio {} wakeup {:?} waits [{}]{current}", thread.id, thread.name, thread.status, thread.context.regs[15], thread.context.regs[14], thread.context.regs[0], thread.wait_address, thread.priority, thread.wakeup_at, waits.join(", "))
            }));
        lines
    }

    /// raises the interrupts of what the GPU's thread finished.
    fn raise_gpu_interrupts(&mut self) {
        for interrupt in self.gpu.take_done() {
            if interrupt == services::gsp::InterruptId::P3d {
                if let Some((at, frame)) = self.p3d_submits.pop_front() {
                    use std::sync::atomic::Ordering::Relaxed;
                    let latency = self.cpu.cycles.saturating_sub(at);
                    PACING[1].fetch_add(1, Relaxed);
                    PACING[2].fetch_add(latency, Relaxed);
                    PACING[3].fetch_max(latency, Relaxed);
                    if self.frames != frame {
                        PACING[4].fetch_add(1, Relaxed);
                    }
                }
            }
            services::gsp::signal_interrupt(self, interrupt);
        }
    }

    pub fn submit_command_list(&mut self, paddr: u32, size: u32, interrupt: Option<services::gsp::InterruptId>) {
        if interrupt == Some(services::gsp::InterruptId::P3d) {
            self.p3d_submits.push_back((self.cpu.cycles, self.frames));
        }
        self.queue_gx(Gx::List { paddr, size }, interrupt);
    }

    /// makes guest memory hold what the host GPU drew over a range, before
    /// something other than a draw reads or writes it.
    #[track_caller]
    pub fn sync_gpu(&mut self, addr: u32, len: u32) {
        let linear_base = self.kernel.linear_base;
        let mut guest = GuestMemory {
            linear_base,
            memory: &mut self.memory,
        };
        self.gpu.sync_memory(&mut guest, addr, len);
    }

    /// writes what a service hands the title, a file it read among them,
    /// over guest memory, after what the host GPU drew there. on the console
    /// the drawing was in memory long before, and the title can have put
    /// the buffer where one it was done drawing to was.
    pub fn write_from_service(&mut self, addr: u32, data: &[u8]) {
        if !data.is_empty() {
            self.sync_gpu(addr, data.len() as u32);
        }
        self.memory.write_bytes(addr, data);
    }

    pub fn memory_fill(&mut self, start: u32, end: u32, value: u32, width: u32, interrupt: Option<services::gsp::InterruptId>) {
        self.queue_gx(Gx::Fill { start, end, value, width }, interrupt);
    }

    pub fn display_transfer(
        &mut self,
        input: u32,
        output: u32,
        input_dimensions: u32,
        output_dimensions: u32,
        flags: u32,
        interrupt: Option<services::gsp::InterruptId>,
    ) {
        self.queue_gx(Gx::Display { input, output, input_dimensions, output_dimensions, flags }, interrupt);
    }

    pub fn texture_copy(
        &mut self,
        input: u32,
        output: u32,
        size: u32,
        input_gap: u32,
        output_gap: u32,
        interrupt: Option<services::gsp::InterruptId>,
    ) {
        self.queue_gx(Gx::Copy { input, output, size, input_gap, output_gap }, interrupt);
    }

    /// the nine words gsp::ImportDisplayCaptureInfo returns, the addresses
    /// virtual, as the title gave them.
    pub fn display_capture_info(&mut self) -> [u32; 9] {
        let top = self.gpu.framebuffers[0];
        let bottom = self.gpu.framebuffers[1];
        let address = |paddr: u32| if paddr == 0 { 0 } else { services::gsp::physical_to_virtual(self, paddr) };
        [
            address(top.address_left()),
            address(top.address_right()),
            top.format,
            top.stride,
            address(bottom.address_left()),
            address(bottom.address_right()),
            bottom.format,
            bottom.stride,
            0,
        ]
    }

    /// a screen as RGBA at the resolution the host's GPU draws at, and its
    /// width and height. a picture the GPU did not draw, or the CPU changed
    /// since, is the console's own grown to it, so the size stays the same
    /// from frame to frame.
    pub fn read_screen_scaled(&mut self, screen: zakuro_common::Screen) -> Screen {
        self.read_scaled(screen, false)
    }

    /// the top screen's picture for the right eye, as read_screen_scaled
    /// gives the left one's, when the title draws in 3D.
    pub fn read_right_eye_scaled(&mut self) -> Option<Screen> {
        self.draws_in_3d().then(|| self.read_scaled(zakuro_common::Screen::Top, true))
    }

    fn read_scaled(&mut self, screen: zakuro_common::Screen, right: bool) -> Screen {
        let (width, height) = (screen.width(), screen.height());
        let scale = self.gpu.scale();
        if let Some(scaled) = self.scaled_screen(screen, right) {
            return scaled;
        }
        // the same memory read and scaled again for every presentation
        // between two frames would be the same picture: read it once
        let slot = match screen {
            _ if right => 2,
            zakuro_common::Screen::Top => 0,
            zakuro_common::Screen::Bottom => 1,
        };
        // the right eye's picture is the top screen's second buffer
        let config = self.gpu.framebuffers[match screen {
            zakuro_common::Screen::Top => 0,
            zakuro_common::Screen::Bottom => 1,
        }];
        let address = if right { config.address_right() } else { config.address_left() };
        let key = (address, config.format, config.stride | (self.lcd_force_black as u32) << 31);
        if let Some((epoch, read_key, picture)) = &self.read_screens[slot] {
            if *epoch == self.screen_epoch && *read_key == key && picture.1 == width * scale {
                return picture.clone();
            }
        }
        let native = self.read_screen_at(screen, right);
        let picture = if scale == 1 {
            (std::sync::Arc::new(native), width, height)
        } else {
            (std::sync::Arc::new(grow(&native, width, scale)), width * scale, height * scale)
        };
        self.read_screens[slot] = Some((self.screen_epoch, key, picture.clone()));
        picture
    }

    /// whether the title draws the top screen in 3D, a picture for each
    /// eye. its format asks for the screen's two buffers, the second for
    /// the right eye, which the console's GSP turns the 3D on for only
    /// with bit 5 set and bit 6 clear.
    pub fn draws_in_3d(&self) -> bool {
        let config = self.gpu.framebuffers[0];
        config.format & 0x60 == 0x20 && config.address_right() != 0
    }

    /// moves the 3D slider, which titles read every frame to decide whether
    /// and how deep to draw in 3D, 0 down and 1 all the way up.
    pub fn set_slider_3d(&mut self, value: f32) {
        self.config.slider_3d = value;
        memory::config::set_slider_3d(self.memory.phys.shared_page_mut(), value);
    }

    /// changes the internal resolution scale the host's GPU draws at from now
    /// on, preserving VRAM render targets and the active LCD screen buffers in
    /// guest memory, and returns the scale it took.
    pub fn set_resolution(&mut self, scale: u32) -> u32 {
        self.gpu.wait_idle();
        let mut keep = vec![(0x1F00_0000, 0x0060_0000)];
        for (index, screen) in [(0, zakuro_common::Screen::Top), (1, zakuro_common::Screen::Bottom)] {
            let config = self.gpu.framebuffers[index];
            let bpp = config.color_format().bytes_per_pixel() as u32;
            let stride = if config.stride == 0 { screen.height() * bpp } else { config.stride };
            let len = screen.width() * stride;
            for address in [config.address_left(), config.address_right()] {
                if address != 0 && len > 0 {
                    let base = services::gsp::physical_to_virtual(self, address);
                    keep.push((base, len));
                }
            }
        }
        let previous = self.gpu.scale();
        let linear_base = self.kernel.linear_base;
        let now = self.gpu.set_scale(&mut GuestMemory { memory: &mut self.memory, linear_base }, scale, &keep);
        self.config.resolution = now;
        if now != previous {
            self.showing = [None, None, None];
            self.pacing = Pacing::default();
        }
        now
    }

    /// Reloads active texture packs for the loaded title (or unloads them when
    /// `enabled` is `false`), returning the number of active replacement
    /// pictures loaded on the GPU (0 when disabled, empty, or in software).
    pub fn reload_texture_packs(&mut self, enabled: bool) -> usize {
        self.config.texture_packs = enabled;
        self.gpu.wait_idle();
        self.pacing.replay_ready = false;
        self.pacing.replay_showing = false;
        let pack = if enabled {
            let program_id = self.title.as_ref().map(|title| title.program_id());
            match (self.config.data_dir.as_deref(), program_id) {
                (Some(data_dir), Some(program_id)) => {
                    let dirs = crate::mods::active_texture_dirs(data_dir, program_id);
                    zakuro_gpu::pack::Pack::open_many(&dirs).map(std::sync::Arc::new)
                }
                _ => None,
            }
        } else {
            None
        };
        let count = pack.as_ref().map_or(0, |p| p.picture_count());
        if let Some(pack_ref) = pack.as_ref() {
            pack_ref.set_dynamic_input_state(self.dynamic_input_state.clone());
        }
        let active = if self.gpu.set_texture_pack(pack) { count } else { 0 };
        self.active_texture_pack_count = active;
        active
    }

    /// Updates live dynamic button prompts in both the mapped 3DS `SharedFont`
    /// (1× A4 sheets + 4× HD native-vector sheets) and any loaded Dolphin-style
    /// `dynamic_input_textures/` mod pack. Takes effect on the very next frame
    /// with zero restart; no-op when unchanged.
    pub fn set_button_prompts(
        &mut self,
        prompts: services::shared_font::PromptGlyphSet,
        dynamic_state: zakuro_gpu::pack::DynamicInputState,
    ) -> bool {
        let mut changed = false;
        if self.active_prompts != prompts {
            self.active_prompts = prompts;
            if self.apply_active_prompts_to_shared_font() {
                changed = true;
            }
        }
        if self.dynamic_input_state != dynamic_state {
            self.dynamic_input_state = dynamic_state.clone();
            if self.gpu.set_dynamic_input_state(dynamic_state) {
                changed = true;
            }
        }
        changed
    }

    /// Patches the currently mapped `SharedFont` physical memory block (if any)
    /// with `self.active_prompts`. Zero-overhead no-op on Nintendo Switch (`horizon`).
    pub(crate) fn apply_active_prompts_to_shared_font(&mut self) -> bool {
        #[cfg(target_os = "horizon")]
        {
            false
        }
        #[cfg(not(target_os = "horizon"))]
        {
            let Some((paddr, size)) = self.shared_font_physical_region() else {
                return false;
            };
            self.gpu.wait_idle();
            services::shared_font::patch_mapped_font(
                &mut self.memory,
                paddr,
                size,
                &self.active_prompts,
                &mut self.prompt_backup,
                self.shared_font_generated,
            )
        }
    }

    #[cfg(not(target_os = "horizon"))]
    fn shared_font_physical_region(&self) -> Option<(u32, u32)> {
        if let Some((_, handle)) = self.services.apt.shared_font {
            if let Some(id) = self.kernel.handles.resolve(handle) {
                if let Some(kernel::object::KObject::SharedMemory(shm)) = self.kernel.objects.get(id) {
                    return Some((shm.paddr, shm.size));
                }
            }
        }
        None
    }

    /// Number of replacement pictures currently active in the loaded texture
    /// packs (0 when disabled, no packs found, or running in software).
    pub fn active_texture_pack_count(&self) -> usize {
        self.active_texture_pack_count
    }

    /// where a screen's picture is on the host's GPU, for a presenter sharing
    /// its device to draw straight from, none when the GPU does not show the
    /// screens itself or did not draw what the screen shows, read_screen_scaled
    /// has that. the presenter's work runs after the GPU draws the picture, so
    /// the newest goes up.
    pub fn gpu_screen(&mut self, screen: zakuro_common::Screen) -> Option<zakuro_gpu::GpuScreen> {
        self.gpu_picture(screen, false)
    }

    /// the top screen's picture for the right eye on the host's GPU, as
    /// gpu_screen gives the left one's, when the title draws in 3D.
    pub fn gpu_right_eye(&mut self) -> Option<zakuro_gpu::GpuScreen> {
        if !self.draws_in_3d() {
            return None;
        }
        self.gpu_picture(zakuro_common::Screen::Top, true)
    }

    /// whether the screens show frame interpolation's pictures in between
    /// at this refresh, and so the title's own at the next.
    pub fn showing_between(&self) -> bool {
        self.pacing.between
    }

    /// Whether `gpu_picture` must keep Left and Right eye interpolated outputs
    /// lockstep-synchronized. Only true when Stereo 3D is actually active on the
    /// host (`gpu.stereo_active()`, i.e. right-eye rendering is NOT skipped).
    /// Titles like Kid Icarus: Uprising keep 3D GSP framebuffer addresses
    /// configured (`draws_in_3d() == true`) even in mono mode (`skip_right_eye = true`);
    /// requiring a right-eye interpolated image when the right eye is skipped causes
    /// mono interpolation to silently fall back to the raw 30 FPS `screen_image`.
    fn needs_stereo_eye_sync(&self, screen: zakuro_common::Screen) -> bool {
        screen == zakuro_common::Screen::Top && self.draws_in_3d() && self.gpu.stereo_active()
    }

    fn gpu_picture(&mut self, screen: zakuro_common::Screen, right: bool) -> Option<zakuro_gpu::GpuScreen> {
        if !self.gpu.shows_directly() {
            return None;
        }
        let probe = zakuro_gpu::stats::probe_start();
        let now = self.screen_ref(screen, right);
        let stereo_top = self.needs_stereo_eye_sync(screen);
        let other_ref = if stereo_top {
            self.screen_ref(zakuro_common::Screen::Top, !right)
        } else {
            None
        };
        zakuro_gpu::stats::probe(zakuro_gpu::stats::P_SCR_REF, probe);
        let now = now?;
        if self.pacing.replay_showing {
            let other_ready = !stereo_top
                || other_ref.is_some_and(|other| self.gpu.replay_image(other).is_some());
            if other_ready {
                if let Some(replayed) = self.gpu.replay_image(now) {
                    return Some(replayed);
                }
            }
        }
        // frame interpolation's picture in between, where the screen has one
        if self.pacing.between {
            let other_ready = !stereo_top
                || other_ref.is_some_and(|other| self.gpu.between_image(other).is_some());
            if other_ready {
                if let Some(between) = self.gpu.between_image(now) {
                    return Some(between);
                }
            }
        }
        self.gpu.screen_image(now)
    }

    /// a screen's picture as the GPU showing the screens has it, or the
    /// picture in between it and the one before, see pace, for saving it.
    /// it waits for the GPU.
    pub fn upright_screen(&mut self, screen: zakuro_common::Screen, between: bool) -> Option<Screen> {
        let now = self.screen_ref(screen, false)?;
        let (image, scale) = self.gpu.upright_picture(now, between)?;
        Some((image, screen.width() * scale, screen.height() * scale))
    }

    /// the picture the host's GPU drew scaled for a screen, when it is still
    /// what the screen shows.
    fn scaled_screen(&mut self, screen: zakuro_common::Screen, right: bool) -> Option<Screen> {
        let (width, height) = (screen.width(), screen.height());
        let index = match screen {
            _ if right => 2,
            zakuro_common::Screen::Top => 0,
            zakuro_common::Screen::Bottom => 1,
        };
        let Some(now) = self.screen_ref(screen, right) else {
            self.showing[index] = None;
            return None;
        };
        // what the screen had a presentation ago goes up now, always that
        // one, so each picture stays up as long as the title kept it
        let show = self.showing[index].replace(now).unwrap_or(now);
        let (image, scale) = self.gpu.scaled_picture(show).or_else(|| self.gpu.scaled_picture(now))?;
        Some((image, width * scale, height * scale))
    }

    /// the picture the host's GPU drew for a screen, when it is still what
    /// the screen shows, the top one's for the right eye when right.
    fn screen_ref(&mut self, screen: zakuro_common::Screen, right: bool) -> Option<zakuro_gpu::ScreenRef> {
        let (width, height) = (screen.width(), screen.height());
        let index = match screen {
            zakuro_common::Screen::Top => 0,
            zakuro_common::Screen::Bottom => 1,
        };
        let config = self.gpu.framebuffers[index];
        let address = if right { config.address_right() } else { config.address_left() };
        let format = config.color_format();
        let bpp = format.bytes_per_pixel() as u32;
        // plain buffers a row per screen column, as display transfers leave
        // them, rows can be longer than the screen
        let stride = if config.stride == 0 { height * bpp } else { config.stride };
        if self.lcd_force_black || address == 0 || !stride.is_multiple_of(bpp) || stride < height * bpp {
            return None;
        }
        // no sync first, that would wait for the GPU to finish the picture.
        // compared where it lies, a copy of both screens every frame costs
        // more than the comparing
        let base = services::gsp::physical_to_virtual(self, address);
        let len = width * stride;
        let mut guest = GuestMemory { linear_base: self.kernel.linear_base, memory: &mut self.memory };
        if let Some(bytes) = guest.slice(base, len as usize) {
            return self.gpu.scaled_screen(base, (height, width), stride / bpp, format, bytes);
        }
        let mut bytes = vec![0u8; len as usize];
        self.memory.read_bytes(base, &mut bytes);
        self.gpu.scaled_screen(base, (height, width), stride / bpp, format, &bytes)
    }

    /// reads one screen into a straight RGBA8 buffer for presentation.
    pub fn read_screen(&mut self, screen: zakuro_common::Screen) -> Vec<u8> {
        self.read_screen_at(screen, false)
    }

    /// the same, the top screen's picture for the right eye when right.
    fn read_screen_at(&mut self, screen: zakuro_common::Screen, right: bool) -> Vec<u8> {
        let index = match screen {
            zakuro_common::Screen::Top => 0,
            zakuro_common::Screen::Bottom => 1,
        };
        let config = self.gpu.framebuffers[index];
        let width = screen.width();
        let height = screen.height();
        let mut out = vec![0u8; (width * height * 4) as usize];

        let address = if right { config.address_right() } else { config.address_left() };
        if self.lcd_force_black || address == 0 {
            return out;
        }

        let format = config.color_format();
        let bpp = format.bytes_per_pixel();
        let stride = if config.stride == 0 {
            height * bpp as u32
        } else {
            config.stride
        };

        let base = services::gsp::physical_to_virtual(self, address);
        let source_len = (stride * width) as usize;
        {
            static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            if N.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 300 == 0 {
                log::info!(target: "zakuro_gpu::diag", "CPU screen read {screen:?}: addr {address:08x} virt {base:08x} stride {} format {:?} {width}x{height}", config.stride, format);
            }
        }
        self.sync_gpu(base, source_len as u32);
        let mut source = vec![0u8; source_len];
        self.memory.read_bytes(base, &mut source);

        for x in 0..width {
            for y in 0..height {
                // column-major in memory, and the panel scans bottom to top.
                let offset = (x * stride + (height - 1 - y) * bpp as u32) as usize;
                if offset + bpp > source.len() {
                    continue;
                }
                let pixel = format.decode(&source[offset..offset + bpp]);
                let dst = ((y * width + x) * 4) as usize;
                out[dst..dst + 4].copy_from_slice(&pixel);
            }
        }
        out
    }

    /// a one-line summary for the window title and the log.
    pub fn status_line(&self) -> String {
        let mut line = format!(
            "frame {} | {} threads | {} modules | {} draws | {} transfers | {} fills | gpu {:.1?}",
            self.frames,
            self.kernel.live_thread_count(),
            self.cro.len(),
            self.gpu.draw_calls,
            self.gpu.transfers,
            self.gpu.fills,
            self.gpu.busy,
        );
        if self.gpu.interpolates() {
            line += &format!(" | in between {}", self.pacing.shown);
        }
        if let Some(library) = &self.recompiled {
            // the fallbacks ran inside recompiled code, which counted them
            let interpreted = self.interpreted_instructions + library.fallbacks();
            let total = (self.interpreted_instructions + self.recompiled_instructions).max(1);
            line += &format!(" | interpreted {:.2}%", interpreted as f64 * 100.0 / total as f64);
        }
        line
    }
}

/// adapter letting the GPU reach guest memory by physical address.
struct GuestMemory<'a> {
    memory: &'a mut Memory,
    linear_base: u32,
}

impl GpuMemory for GuestMemory<'_> {
    fn read(&mut self, addr: u32, out: &mut [u8]) {
        self.memory.read_bytes(addr, out);
    }

    fn write(&mut self, addr: u32, data: &[u8]) {
        self.memory.write_bytes(addr, data);
    }

    fn read_u32(&mut self, addr: u32) -> u32 {
        // not as the CPU reads, which could have the GPU write back from
        // inside itself
        self.memory.peek32(addr)
    }

    fn guard(&mut self, addr: u32, len: u32) {
        self.memory.guard_cpu_reads(addr, len);
    }

    fn guard_writes(&mut self, addr: u32, len: u32) {
        self.memory.guard_cpu_writes(addr, len);
    }

    fn slice(&mut self, addr: u32, len: usize) -> Option<&[u8]> {
        self.slice_mut(addr, len).map(|slice| &*slice)
    }

    fn slice_mut(&mut self, addr: u32, len: usize) -> Option<&mut [u8]> {
        // the linear heap and VRAM are physical memory in order, so what
        // translate made of a physical address leads back to it. VRAM first,
        // from the old linear heap's base a New 3DS's heap size reaches it
        let physical = if (VRAM_VADDR..VRAM_VADDR + VRAM_SIZE).contains(&addr) {
            VRAM_PADDR + (addr - VRAM_VADDR)
        } else if addr >= self.linear_base && addr - self.linear_base < FCRAM_SIZE_NEW3DS {
            FCRAM_PADDR + (addr - self.linear_base)
        } else {
            return None;
        };
        self.memory.phys.host_slice_mut(physical, u32::try_from(len).ok()?)
    }

    fn translate(&self, paddr: u32) -> u32 {
        if paddr >= FCRAM_PADDR {
            self.linear_base + (paddr - FCRAM_PADDR)
        } else if (VRAM_PADDR..VRAM_PADDR + VRAM_SIZE).contains(&paddr) {
            VRAM_VADDR + (paddr - VRAM_PADDR)
        } else {
            paddr
        }
    }
}

/// writes back what the GPU drew over a range, for a read of the CPU
/// waiting on it.
///
/// # Safety
///
/// gpu has to be the system's GPU, which nothing else holds while the CPU
/// runs.
unsafe fn sync_for_cpu(gpu: *mut (), linear_base: u32, memory: &mut Memory, addr: u32, len: u32) {
    log::debug!(
        target: "zakuro_core::memory",
        "the CPU reads 0x{addr:08X}..0x{:08X}, which the GPU drew, written back first",
        addr.wrapping_add(len)
    );
    let _timer = zakuro_gpu::stats::time(&zakuro_gpu::stats::SYNC);
    zakuro_gpu::stats::SYNCS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let gpu: &mut Gpu = unsafe { &mut *(gpu as *mut gpu_thread::GpuCell) };
    gpu.sync_depth(&mut GuestMemory { memory, linear_base }, addr, len);
}

/// writes back what the GPU drew over a range, for a write of the CPU
/// landing over it.
///
/// # Safety
///
/// as sync_for_cpu.
unsafe fn sync_for_cpu_write(gpu: *mut (), linear_base: u32, memory: &mut Memory, addr: u32, len: u32) {
    log::debug!(
        target: "zakuro_core::memory",
        "the CPU writes 0x{addr:08X}..0x{:08X}, which the GPU drew, written back first",
        addr.wrapping_add(len)
    );
    let _timer = zakuro_gpu::stats::time(&zakuro_gpu::stats::SYNC);
    zakuro_gpu::stats::SYNCS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if len >= 0x10000 {
        static WRITES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        if WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 100 == 0 {
            log::info!(target: "zakuro_gpu::diag", "big CPU write over GPU memory {addr:08x}+{len:x}");
        }
    }
    let gpu: &mut Gpu = unsafe { &mut *(gpu as *mut gpu_thread::GpuCell) };
    gpu.sync_memory(&mut GuestMemory { memory, linear_base }, addr, len);
}

/// waits for the GPU's thread, before the CPU's side touches the guards the
/// thread sets.
///
/// # Safety
///
/// as sync_for_cpu.
unsafe fn wait_for_gpu(gpu: *mut ()) {
    unsafe { &*(gpu as *mut gpu_thread::GpuCell) }.wait_idle_as(1);
}

impl Drop for System {
    /// what the interpreter ran lasts past the run.
    fn drop(&mut self) {
        // the GPU's thread works on memory, which goes first
        self.gpu.wait_idle();
        services::uds::disconnect_room(self);
        if let Some(hints) = &mut self.hints {
            hints.save();
        }
    }
}

/// an RGBA picture of a given width grown by a whole factor, each pixel
/// repeated.
fn grow(pixels: &[u8], width: u32, scale: u32) -> Vec<u8> {
    let (width, scale) = (width as usize, scale as usize);
    let mut out = Vec::with_capacity(pixels.len() * scale * scale);
    for row in pixels.chunks_exact(width * 4) {
        let mut grown = Vec::with_capacity(row.len() * scale);
        for pixel in row.as_chunks::<4>().0 {
            for _ in 0..scale {
                grown.extend_from_slice(pixel);
            }
        }
        for _ in 0..scale {
            out.extend_from_slice(&grown);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel::object::KObject;
    use kernel::thread::ThreadStatus;
    use zakuro_cpu::Bus;

    fn mutex_state(system: &System, handle: u32) -> (Option<ThreadId>, u32) {
        let object = system.kernel.handles.resolve(handle).expect("a mutex handle");
        match system.kernel.objects.get(object) {
            Some(KObject::Mutex(mutex)) => (mutex.owner, mutex.lock_count),
            _ => panic!("not a mutex"),
        }
    }

    /// a holder that took a mutex twice, through svcCreateMutex locked and
    /// svcWaitSynchronization1, and a waiter blocked on it, with the holder
    /// back on the core.
    fn holder_and_waiter(system: &mut System) -> (ThreadId, ThreadId, u32) {
        let holder = system.kernel.create_thread("holder", 0x0010_0000, 0x1000_0000, 0, 0x30, 0);
        let waiter = system.kernel.create_thread("waiter", 0x0010_0000, 0x0FF0_0000, 0, 0x30, 0);
        system.map_tls_page(holder);
        system.map_tls_page(waiter);
        system.kernel.schedule(&mut system.cpu, 0);
        assert_eq!(system.kernel.current_thread, Some(holder));
        system.cpu.regs[1] = 1;
        kernel::svc::dispatch(system, 0x13);
        let handle = system.cpu.regs[1];
        let wait = |system: &mut System| {
            system.cpu.regs[0] = handle;
            system.cpu.regs[2] = u32::MAX;
            system.cpu.regs[3] = u32::MAX;
            kernel::svc::dispatch(system, 0x24);
        };
        wait(system);
        assert_eq!(mutex_state(system, handle), (Some(holder), 2));
        system.kernel.current_thread = Some(waiter);
        system.kernel.thread_mut(waiter).status = ThreadStatus::Running;
        system.kernel.thread_mut(holder).status = ThreadStatus::Ready;
        wait(system);
        assert_eq!(system.kernel.thread(waiter).status, ThreadStatus::WaitSync);
        system.kernel.current_thread = Some(holder);
        system.kernel.thread_mut(holder).status = ThreadStatus::Running;
        system.kernel.reschedule_pending = false;
        (holder, waiter, handle)
    }

    /// the holder ended with the mutex all given back, and the waiter gets it
    /// once at the next schedule.
    fn waiter_gets_it(system: &mut System, (holder, waiter, handle): (ThreadId, ThreadId, u32)) {
        assert_eq!(system.kernel.thread(holder).status, ThreadStatus::Dead);
        assert_eq!(mutex_state(system, handle), (None, 0));
        let tick = system.cpu.cycles;
        system.kernel.schedule(&mut system.cpu, tick);
        assert_eq!(system.kernel.current_thread, Some(waiter), "{}", system.kernel.describe_wait(waiter));
        assert!(matches!(system.kernel.thread(waiter).wait_result, Some(WaitResult::Signaled(0))));
        assert_eq!(mutex_state(system, handle), (Some(waiter), 1));
    }

    #[test]
    fn svc_exit_thread_lets_go_of_the_mutexes() {
        let mut system = System::new(Config::default());
        let threads = holder_and_waiter(&mut system);
        kernel::svc::dispatch(&mut system, 0x09);
        waiter_gets_it(&mut system, threads);
    }

    #[test]
    fn returning_from_the_entry_point_lets_go_of_the_mutexes() {
        let mut system = System::new(Config::default());
        let threads = holder_and_waiter(&mut system);
        system.cpu.regs[15] = THREAD_EXIT_MAGIC;
        assert_eq!(system.step(None), StepOutcome::Ran);
        waiter_gets_it(&mut system, threads);
    }

    #[test]
    fn a_branch_to_unmapped_memory_lets_go_of_the_mutexes() {
        let mut system = System::new(Config::default());
        let threads = holder_and_waiter(&mut system);
        system.cpu.regs[15] = 0x0000_1000;
        assert!(!system.memory.is_executable(0x0000_1000));
        assert_eq!(system.step(None), StepOutcome::Ran);
        waiter_gets_it(&mut system, threads);
    }

    /// one thread at the entry create_thread gives, its code a branch to
    /// itself, current and running.
    fn one_spinning_thread(system: &mut System) -> ThreadId {
        one_thread_running(system, &[0xEAFF_FFFE])
    }

    /// one thread running code at 0x00100000, current, with its stack and
    /// r0 in the same page, the stack at 0x00100F00 and r0 at 0x00100800.
    fn one_thread_running(system: &mut System, code: &[u32]) -> ThreadId {
        use memory::{MemoryState, Permission};
        let block = system.memory.phys.allocate(memory::MemoryRegion::Application, 0x1000).unwrap();
        system.memory.map(0x0010_0000, block.addr, 0x1000, Permission::RW | Permission::EXECUTE, MemoryState::Code);
        for (index, word) in code.iter().enumerate() {
            system.memory.write32(0x0010_0000 + index as u32 * 4, *word);
        }
        let id = system.kernel.create_thread("main", 0x0010_0000, 0x0010_0F00, 0, 0x30, 0);
        system.map_tls_page(id);
        system.kernel.schedule(&mut system.cpu, 0);
        assert_eq!(system.kernel.current_thread, Some(id));
        system.cpu.regs[0] = 0x0010_0800;
        id
    }

    /// runs steps until the run gets to tick or steps runs out, how many it
    /// took.
    fn steps_to(system: &mut System, tick: u64, steps: usize) -> usize {
        (0..steps).take_while(|_| {
            system.step(None);
            system.cpu.cycles < tick
        }).count() + 1
    }

    /// a thread alone on the core spinning on nothing waits for the next
    /// event, the next audio frame here, instead of the interpreter running
    /// every turn of its loop until then.
    #[test]
    fn a_thread_spinning_alone_skips_to_the_next_event() {
        let mut system = System::new(Config::default());
        one_spinning_thread(&mut system);
        let audio = system.next_audio_frame;
        assert!(steps_to(&mut system, audio, 40_000) < 20_000, "skipped");
        assert_eq!(system.cpu.cycles, audio, "to the audio frame, not past it");
        assert!(system.idle.skipped > 0);
    }

    /// a loop that counts in memory changes something every turn, and runs
    /// every one of them.
    #[test]
    fn a_loop_that_counts_is_not_skipped() {
        let mut system = System::new(Config::default());
        // ldr r1, [r0]; add r1, r1, #1; str r1, [r0]; b back
        one_thread_running(&mut system, &[0xE590_1000, 0xE281_1001, 0xE580_1000, 0xEAFF_FFFB]);
        for _ in 0..40_000 {
            system.step(None);
        }
        assert_eq!(system.idle.skipped, 0);
        assert_eq!(system.memory.read32(0x0010_0800), 10_000, "every turn counted");
    }

    /// a loop that puts back what it wrote, the way taking and letting go of
    /// a lock does, and pushes and pops, changes nothing and is skipped.
    #[test]
    fn a_loop_that_puts_back_what_it_wrote_is_skipped() {
        let mut system = System::new(Config::default());
        // ldr r1, [r0]; add r1, r1, #1; str r1, [r0]; sub r1, r1, #1;
        // str r1, [r0]; push {r4, lr}; pop {r4, lr}; b back
        let code = [0xE590_1000, 0xE281_1001, 0xE580_1000, 0xE241_1001, 0xE580_1000, 0xE92D_4010, 0xE8BD_4010, 0xEAFF_FFF7];
        one_thread_running(&mut system, &code);
        system.memory.write32(0x0010_0800, 7);
        let audio = system.next_audio_frame;
        assert!(steps_to(&mut system, audio, 40_000) < 20_000, "skipped");
        assert_eq!(system.memory.read32(0x0010_0800), 7);
    }

    /// a skip stops at the wake of a thread sleeping, which gets the core
    /// then.
    #[test]
    fn a_skip_stops_where_a_sleeping_thread_wakes() {
        let mut system = System::new(Config::default());
        one_spinning_thread(&mut system);
        let sleeper = system.kernel.create_thread("sleeper", 0x0010_0000, 0x0010_0E00, 0, 0x20, 0);
        system.map_tls_page(sleeper);
        let thread = system.kernel.thread_mut(sleeper);
        thread.status = ThreadStatus::Sleeping;
        thread.wakeup_at = Some(20_000);
        let steps = (0..40_000).take_while(|_| {
            system.step(None);
            system.kernel.current_thread != Some(sleeper)
        });
        assert!(steps.count() < 20_000, "skipped");
        assert!((20_000..20_008).contains(&system.cpu.cycles), "woke at {}", system.cpu.cycles);
    }

    /// waits on a handle for good, as svcWaitSynchronization1.
    fn wait_on(system: &mut System, handle: u32) {
        system.cpu.regs[0] = handle;
        system.cpu.regs[2] = u32::MAX;
        system.cpu.regs[3] = u32::MAX;
        kernel::svc::dispatch(system, 0x24);
    }

    /// steps until the thread runs again, the tick it does.
    fn runs_again(system: &mut System, id: ThreadId) -> u64 {
        for _ in 0..1000 {
            if system.kernel.current_thread == Some(id) && system.kernel.thread(id).status == ThreadStatus::Running {
                return system.cpu.cycles;
            }
            system.step(None);
        }
        panic!("the thread never ran again");
    }

    /// a wait the very next schedule ends, on a thread that keeps the core
    /// as nothing else can run, returns its result before the thread goes
    /// on, rather than the handle it was given, written over later.
    #[test]
    fn a_wait_the_next_schedule_ends_returns_its_result() {
        let mut system = System::new(Config::default());
        let id = one_spinning_thread(&mut system);
        system.cpu.regs[1] = 0;
        kernel::svc::dispatch(&mut system, 0x17);
        let event = system.cpu.regs[1];
        wait_on(&mut system, event);
        assert_eq!(system.kernel.thread(id).status, ThreadStatus::WaitSync);
        let object = system.kernel.resolve(event).unwrap();
        system.kernel.signal_event(object);
        system.step(None);
        assert_eq!(system.kernel.current_thread, Some(id));
        assert_eq!(system.cpu.regs[0], 0, "the wait's result, not the handle");
    }

    /// the top screen's second buffer is the right eye's only while its
    /// format asks for the 3D the way the console's GSP takes it, bit 5 set
    /// and bit 6 clear, and the title gave it one.
    #[test]
    fn the_right_eye_shows_only_while_the_title_asks_for_3d() {
        let mut system = System::new(Config::default());
        let config = &mut system.gpu.framebuffers[0];
        config.address_a_left = 0x1830_0000;
        config.address_a_right = 0x1834_6500;
        for (format, right) in [(0x20, true), (0x60, false), (0x40, false), (0x00, false)] {
            system.gpu.framebuffers[0].format = 0x0300 | format | 1;
            assert_eq!(system.draws_in_3d(), right, "format 0x{format:X}");
        }
        system.gpu.framebuffers[0].address_a_right = 0;
        system.gpu.framebuffers[0].format = 0x0321;
        assert!(!system.draws_in_3d(), "no buffer for the right eye");
        // the slider games read moves with it
        system.set_slider_3d(0.5);
        let page = system.memory.phys.shared_page_mut();
        assert_eq!((f32::from_le_bytes(page[0x80..0x84].try_into().unwrap()), page[0x84]), (0.5, 0), "the LED not forced off");
    }

    /// Regression test: titles like Kid Icarus: Uprising keep 3D GSP framebuffer
    /// addresses configured (`draws_in_3d() == true`) even when Stereo 3D is Off
    /// and the host skips right-eye draws (`skip_right_eye = true`). In that mono
    /// mode, `gpu_picture(Top)` must NOT wait for a right-eye interpolated image,
    /// otherwise mono interpolation silently falls back to the raw 30 FPS frame.
    #[test]
    fn mono_mode_with_3d_framebuffers_does_not_block_interpolation_on_right_eye() {
        use std::sync::atomic::Ordering::Relaxed;
        let mut system = System::new(Config::default());
        let config = &mut system.gpu.framebuffers[0];
        config.address_a_left = 0x1830_0000;
        config.address_a_right = 0x1834_6500;
        config.format = 0x0321; // bit 5 set, bit 6 clear -> 3D format

        // Stereo 3D enabled (right eye rendered): top screen requires eye lockstep,
        // bottom screen does not.
        system.gpu.flags().skip_right_eye.store(false, Relaxed);
        assert!(system.draws_in_3d());
        assert!(system.needs_stereo_eye_sync(zakuro_common::Screen::Top));
        assert!(!system.needs_stereo_eye_sync(zakuro_common::Screen::Bottom));

        // Stereo 3D off (mono mode, right eye skipped): top screen must NOT require
        // a right-eye interpolated image even though guest GSP still has 3D addresses.
        system.gpu.flags().skip_right_eye.store(true, Relaxed);
        assert!(system.draws_in_3d());
        assert!(!system.needs_stereo_eye_sync(zakuro_common::Screen::Top));
        assert!(!system.needs_stereo_eye_sync(zakuro_common::Screen::Bottom));
    }

    /// a zero sleep with nobody else ready to run is a no-op: the calling
    /// thread keeps the core, and no scheduling pass is due. titles poll a
    /// worker in a tight svcSleepThread(0) loop, and paying a full pass per
    /// iteration there was most of what one such title spent.
    #[test]
    fn a_zero_sleep_with_nobody_else_ready_does_not_schedule() {
        let mut system = System::new(Config::default());
        let id = one_spinning_thread(&mut system);
        system.kernel.reschedule_pending = false;
        system.cpu.regs[0] = 0;
        system.cpu.regs[1] = 0;
        kernel::svc::dispatch(&mut system, 0x0A);
        assert_eq!(system.kernel.thread(id).status, ThreadStatus::Running, "it keeps the core");
        assert!(!system.kernel.reschedule_pending, "no pass is due");
        assert_eq!(system.cpu.regs[0], 0);
    }

    /// a zero sleep with another thread ready still steps aside, so a title
    /// polling a worker keeps handing it the core.
    #[test]
    fn a_zero_sleep_with_another_ready_steps_aside() {
        let mut system = System::new(Config::default());
        let first = one_spinning_thread(&mut system);
        let second = system.kernel.create_thread("second", 0x0010_0000, 0x0FF0_0000, 0, 0x30, 0);
        system.map_tls_page(second);
        system.kernel.thread_mut(second).status = ThreadStatus::Ready;
        system.cpu.regs[0] = 0;
        system.cpu.regs[1] = 0;
        kernel::svc::dispatch(&mut system, 0x0A);
        assert_eq!(system.kernel.thread(first).status, ThreadStatus::Sleeping, "it steps aside");
        assert!(system.kernel.reschedule_pending, "the ready thread gets a pass");
    }

    /// a zero sleep while a thread is due to wake still has the pass then,
    /// so that thread wakes on time, not at the next preemption.
    #[test]
    fn a_zero_sleep_wakes_a_thread_that_is_due() {
        let mut system = System::new(Config::default());
        let first = one_spinning_thread(&mut system);
        let second = system.kernel.create_thread("second", 0x0010_0000, 0x0FF0_0000, 0, 0x30, 0);
        system.map_tls_page(second);
        let thread = system.kernel.thread_mut(second);
        thread.status = ThreadStatus::Sleeping;
        thread.wakeup_at = Some(system.cpu.cycles);
        system.kernel.reschedule_pending = false;
        system.cpu.regs[0] = 0;
        system.cpu.regs[1] = 0;
        kernel::svc::dispatch(&mut system, 0x0A);
        assert_eq!(system.kernel.thread(first).status, ThreadStatus::Sleeping, "it steps aside for the pass");
        assert!(system.kernel.reschedule_pending, "the sleeper due gets a pass");
    }

    /// a timer fires at its tick, not at the next frame, and the thread on
    /// it wakes then. a pulse timer is gone once it woke a waiter, and comes
    /// again a period after it was due.
    #[test]
    fn a_timer_fires_at_its_tick() {
        let mut system = System::new(Config::default());
        let id = one_spinning_thread(&mut system);
        // a pulse timer, due in a millisecond and every millisecond after
        system.cpu.regs[1] = 2;
        kernel::svc::dispatch(&mut system, 0x1A);
        let timer = system.cpu.regs[1];
        system.cpu.regs[0] = timer;
        system.cpu.regs[2] = 1_000_000;
        system.cpu.regs[3] = 0;
        system.cpu.regs[1] = 1_000_000;
        system.cpu.regs[4] = 0;
        kernel::svc::dispatch(&mut system, 0x1B);
        let period = kernel::thread::nanos_to_ticks(1_000_000);

        wait_on(&mut system, timer);
        let woke = runs_again(&mut system, id);
        assert!((period..period + PREEMPT_INTERVAL).contains(&woke), "woke at {woke}, due at {period}");
        assert_eq!(system.cpu.regs[0], 0);

        wait_on(&mut system, timer);
        assert_eq!(system.kernel.thread(id).status, ThreadStatus::WaitSync, "the pulse is gone");
        let woke = runs_again(&mut system, id);
        assert!((2 * period..2 * period + PREEMPT_INTERVAL).contains(&woke), "woke at {woke}, due at {}", 2 * period);
    }

    /// a pulse timer due in a millisecond and every millisecond after.
    fn pulse_timer(system: &mut System) -> u32 {
        system.cpu.regs[1] = 2;
        kernel::svc::dispatch(system, 0x1A);
        let timer = system.cpu.regs[1];
        system.cpu.regs[0] = timer;
        system.cpu.regs[2] = 1_000_000;
        system.cpu.regs[3] = 0;
        system.cpu.regs[1] = 1_000_000;
        system.cpu.regs[4] = 0;
        kernel::svc::dispatch(system, 0x1B);
        timer
    }

    /// a pulse timer releases every thread waiting on it when it fires, not
    /// only the first, and a fire nothing waits for is lost.
    #[test]
    fn a_pulse_timer_wakes_every_waiter_then_clears() {
        let mut system = System::new(Config::default());
        let first = one_spinning_thread(&mut system);
        let second = system.kernel.create_thread("second", 0x0010_0000, 0x0FF0_0000, 0, 0x30, 0);
        system.map_tls_page(second);
        let timer = pulse_timer(&mut system);
        let period = kernel::thread::nanos_to_ticks(1_000_000);
        for id in [first, second] {
            system.kernel.current_thread = Some(id);
            system.kernel.thread_mut(id).status = ThreadStatus::Running;
            wait_on(&mut system, timer);
            assert_eq!(system.kernel.thread(id).status, ThreadStatus::WaitSync);
        }
        system.kernel.current_thread = None;
        while system.cpu.cycles < period {
            system.step(None);
        }
        system.step(None);
        for id in [first, second] {
            assert_ne!(system.kernel.thread(id).status, ThreadStatus::WaitSync, "thread {id} woke");
        }

        // the next fire comes with nothing waiting, and is gone after
        system.cpu.cycles = 2 * period + 10;
        system.kernel.current_thread = Some(first);
        system.kernel.thread_mut(first).status = ThreadStatus::Running;
        wait_on(&mut system, timer);
        assert_eq!(system.kernel.thread(first).status, ThreadStatus::WaitSync, "the fire nothing waited for is lost");
    }

    /// cancelling a timer that came due before the scheduler looked keeps
    /// its fire, as the console's had already happened.
    #[test]
    fn cancelling_a_timer_due_keeps_its_fire() {
        let mut system = System::new(Config::default());
        let id = one_spinning_thread(&mut system);
        system.cpu.regs[1] = 0;
        kernel::svc::dispatch(&mut system, 0x1A);
        let timer = system.cpu.regs[1];
        system.cpu.regs[0] = timer;
        system.cpu.regs[2] = 1_000_000;
        system.cpu.regs[3] = 0;
        system.cpu.regs[1] = 0;
        system.cpu.regs[4] = 0;
        kernel::svc::dispatch(&mut system, 0x1B);
        let other = system.kernel.create_thread("other", 0x0010_0000, 0x0FF0_0000, 0, 0x30, 0);
        system.map_tls_page(other);
        wait_on(&mut system, timer);
        // the other thread cancels it after it came due
        system.cpu.cycles = kernel::thread::nanos_to_ticks(1_000_000) + 100;
        system.kernel.current_thread = Some(other);
        system.kernel.thread_mut(other).status = ThreadStatus::Running;
        system.cpu.regs[0] = timer;
        kernel::svc::dispatch(&mut system, 0x1C);
        let tick = system.cpu.cycles;
        system.kernel.schedule(&mut system.cpu, tick);
        assert_ne!(system.kernel.thread(id).status, ThreadStatus::WaitSync, "the waiter woke");
    }

    /// a handle closed while a thread waits on its object neither wakes the
    /// thread as if it was signalled nor gives the object's place to the
    /// next one made, and the object goes once the wait is over.
    #[test]
    fn closing_what_a_thread_waits_on_keeps_it_waiting() {
        let mut system = System::new(Config::default());
        let id = one_spinning_thread(&mut system);
        system.cpu.regs[1] = 0;
        kernel::svc::dispatch(&mut system, 0x17);
        let event = system.cpu.regs[1];
        let object = system.kernel.resolve(event).unwrap();
        // for a millisecond
        system.cpu.regs[0] = event;
        system.cpu.regs[2] = 1_000_000;
        system.cpu.regs[3] = 0;
        kernel::svc::dispatch(&mut system, 0x24);
        let other = system.kernel.create_thread("other", 0x0010_0000, 0x0FF0_0000, 0, 0x30, 0);
        system.map_tls_page(other);
        system.kernel.current_thread = Some(other);
        system.kernel.thread_mut(other).status = ThreadStatus::Running;
        system.cpu.regs[0] = event;
        kernel::svc::dispatch(&mut system, 0x23);
        let tick = system.cpu.cycles;
        system.kernel.schedule(&mut system.cpu, tick);
        assert_eq!(system.kernel.thread(id).status, ThreadStatus::WaitSync, "not woken as if signalled");
        system.cpu.regs[1] = 0;
        kernel::svc::dispatch(&mut system, 0x17);
        assert_ne!(system.kernel.resolve(system.cpu.regs[1]), Some(object));

        let late = kernel::thread::nanos_to_ticks(1_000_000) + 1;
        system.kernel.schedule(&mut system.cpu, late);
        assert!(matches!(system.kernel.thread(id).wait_result, Some(kernel::thread::WaitResult::TimedOut)));
        assert!(system.kernel.objects.get(object).is_none(), "gone after the wait");
    }

    /// a pulse event wakes what waits on it when signalled and is gone
    /// after, the next wait on it waits.
    #[test]
    fn a_pulse_event_does_not_stay_signalled() {
        let mut system = System::new(Config::default());
        let id = one_spinning_thread(&mut system);
        system.cpu.regs[1] = 2;
        kernel::svc::dispatch(&mut system, 0x17);
        let event = system.cpu.regs[1];
        wait_on(&mut system, event);
        let object = system.kernel.resolve(event).unwrap();
        system.kernel.signal_event(object);
        runs_again(&mut system, id);
        wait_on(&mut system, event);
        assert_eq!(system.kernel.thread(id).status, ThreadStatus::WaitSync);
    }

    /// an arbiter wait's timeout takes r5 as its high word, -1 waits for
    /// good.
    #[test]
    fn an_arbiter_timeout_is_64_bits() {
        let mut system = System::new(Config::default());
        let id = one_spinning_thread(&mut system);
        kernel::svc::dispatch(&mut system, 0x21);
        let arbiter = system.cpu.regs[1];
        let address = system.kernel.thread(id).tls + 0x100;
        system.memory.write32(address, 0);
        for (low, high, wakes) in [(u32::MAX, u32::MAX, false), (0x2A05_F200, 1, true)] {
            system.kernel.thread_mut(id).status = ThreadStatus::Running;
            system.cpu.regs[0] = arbiter;
            system.cpu.regs[1] = address;
            // wait if less than, with a timeout
            system.cpu.regs[2] = 3;
            system.cpu.regs[3] = 1;
            system.cpu.regs[4] = low;
            system.cpu.regs[5] = high;
            kernel::svc::dispatch(&mut system, 0x22);
            let wakeup = system.kernel.thread(id).wakeup_at;
            assert_eq!(wakeup.is_some(), wakes);
            if wakes {
                // five seconds
                let five = kernel::thread::nanos_to_ticks(5_000_000_000);
                assert!(wakeup.unwrap() >= five, "{wakeup:?}");
            }
        }
    }

    /// a thread whose timed arbiter wait ran out, and that then ended, left
    /// its entry on the arbiter. a signal for one waiter on the address
    /// passes over it to the thread really waiting there, and the dead one
    /// stays dead.
    #[test]
    fn an_arbiter_signal_wakes_only_threads_still_waiting() {
        let mut system = System::new(Config::default());
        let ended = system.kernel.create_thread("ended", 0x0010_0000, 0x1000_0000, 0, 0x30, 0);
        let signaller = system.kernel.create_thread("signaller", 0x0010_0000, 0x0FF0_0000, 0, 0x30, 0);
        let parked = system.kernel.create_thread("parked", 0x0010_0000, 0x0FE0_0000, 0, 0x30, 0);
        for id in [ended, signaller, parked] {
            system.map_tls_page(id);
        }
        system.kernel.schedule(&mut system.cpu, 0);
        assert_eq!(system.kernel.current_thread, Some(ended));
        kernel::svc::dispatch(&mut system, 0x21);
        let arbiter = system.cpu.regs[1];
        let address = system.kernel.thread(ended).tls + 0x100;
        system.memory.write32(address, 0);
        let arbitrate = |system: &mut System, who: ThreadId, kind: u32| {
            system.kernel.current_thread = Some(who);
            system.kernel.thread_mut(who).status = ThreadStatus::Running;
            system.cpu.regs[0] = arbiter;
            system.cpu.regs[1] = address;
            system.cpu.regs[2] = kind;
            system.cpu.regs[3] = 1;
            system.cpu.regs[4] = 1000;
            kernel::svc::dispatch(system, 0x22);
        };
        // waits if less than 1, for a microsecond, and times out
        arbitrate(&mut system, ended, 3);
        system.kernel.current_thread = None;
        system.kernel.schedule(&mut system.cpu, 1_000_000);
        assert!(matches!(system.kernel.thread(ended).wait_result, Some(WaitResult::TimedOut)));
        // then ends
        system.kernel.current_thread = Some(ended);
        system.kernel.thread_mut(ended).status = ThreadStatus::Running;
        kernel::svc::dispatch(&mut system, 0x09);
        // another waits for good, and a third signals one waiter
        arbitrate(&mut system, parked, 1);
        assert_eq!(system.kernel.thread(parked).status, ThreadStatus::WaitArbiter);
        arbitrate(&mut system, signaller, 0);
        assert_eq!(system.kernel.thread(ended).status, ThreadStatus::Dead);
        assert_eq!(system.kernel.thread(parked).status, ThreadStatus::Ready);
    }
}

impl System {
    /// ZAKURO_STUCK_PC=<hex>: once the interpreter has been at that address
    /// 20000 times, the registers, the words r1 and r0 point at and the
    /// stack, once, to name what fed a loop that never ends (diagnostics).
    fn note_stuck(&mut self, pc: u32) {
        use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
        static WATCHED: std::sync::OnceLock<Vec<u32>> = std::sync::OnceLock::new();
        static HITS: AtomicU64 = AtomicU64::new(0);
        let watched = WATCHED.get_or_init(|| {
            std::env::var("ZAKURO_STUCK_PC")
                .map(|v| v.split(',').filter_map(|pc| u32::from_str_radix(pc.trim().trim_start_matches("0x"), 16).ok()).collect())
                .unwrap_or_default()
        });
        if watched.is_empty() || !watched.contains(&pc) || { let hit = HITS.fetch_add(1, Relaxed); hit < 2_000 || hit % 5_000 != 2_000 } {
            return;
        }
        use zakuro_cpu::Bus as _;
        let regs = self.cpu.regs;
        let vfp = self.cpu.vfp.regs;
        log::warn!("stuck at {pc:08X}: r {:08X?}", regs);
        log::warn!(
            "stuck at {pc:08X}: s0-s15 {:?}",
            vfp[..16].iter().map(|bits| format!("{:08X}={}", bits, f32::from_bits(*bits))).collect::<Vec<_>>()
        );
        log::warn!("stuck at {pc:08X}: fpscr {:08X}", self.cpu.vfp.fpscr);
        for (name, base) in [("r1", regs[1]), ("r0", regs[0])] {
            let words: Vec<String> = (0..16u32)
                .map(|i| {
                    let bits = self.memory.read32(base.wrapping_add(i * 4));
                    format!("{bits:08X}={}", f32::from_bits(bits))
                })
                .collect();
            log::warn!("stuck at {pc:08X}: [{name}={base:08X}] {}", words.join(" "));
        }
        // a list walked through the word at +4 (the 0xA4C5E8 loop): where it turns back on itself
        let mut node = regs[1];
        let mut chain = Vec::new();
        for _ in 0..24 {
            let flag = self.memory.read32(node.wrapping_add(0x10)) & 0xFF;
            chain.push(format!("{node:08X}(f{flag:02X})"));
            node = self.memory.read32(node.wrapping_add(4));
        }
        log::warn!("stuck at {pc:08X}: list from r1 by +4: {}", chain.join(" -> "));
        for (index, base) in [regs[1], self.memory.read32(regs[1].wrapping_add(4))].into_iter().enumerate() {
            let words: Vec<String> = (0..12u32).map(|i| format!("{:08X}", self.memory.read32(base.wrapping_sub(0x10).wrapping_add(i * 4)))).collect();
            log::warn!("stuck at {pc:08X}: node {index} {base:08X} from -0x10: {}", words.join(" "));
        }
        let stack: Vec<String> = (0..48u32).map(|i| format!("{:08X}", self.memory.read32(regs[13].wrapping_add(i * 4)))).collect();
        log::warn!("stuck at {pc:08X}: stack at {:08X}: {}", regs[13], stack.join(" "));
    }
}

#[cfg(test)]
mod pace_tests {
    use super::*;

    /// Simulates the twins & smooth outcomes across a sequence of flip gaps
    /// (assuming each frame drawn with twins armed reports `matches.smooth() == true`,
    /// whereas a frame drawn with twins off reports `moved == 0` -> `smooth() == false`).
    fn simulate_gaps(gaps: &[u64]) -> Vec<(bool, bool)> {
        let mut refreshes = 0u64;
        let mut new_at = 0u64;
        let mut last_gap = 0u64;
        let mut twins = false;
        let mut out = Vec::new();
        for &gap in gaps {
            for _ in 1..gap {
                refreshes += 1;
                let elapsed = refreshes - new_at;
                if elapsed > 2 && pace_idle_disarms_twins(elapsed, last_gap) {
                    twins = false;
                }
            }
            refreshes += 1;
            let actual_gap = refreshes - new_at;
            assert_eq!(actual_gap, gap);
            let prev_gap = std::mem::replace(&mut last_gap, actual_gap);
            new_at = refreshes;
            let smooth = actual_gap == 2 && twins;
            twins = pace_keep_twins(actual_gap, prev_gap, false);
            out.push((smooth, twins));
        }
        out
    }

    /// Simulates arbitrary-`t` replay pacing across a sequence of flip gaps,
    /// returning `(committed, twins, replay_span_vblanks)` per flip.
    fn simulate_replay_gaps(gaps: &[u64]) -> Vec<(bool, bool, u8)> {
        let mut refreshes = 0u64;
        let mut new_at = 0u64;
        let mut last_gap = 0u64;
        let mut steady_gap = 0u64;
        let mut prev_was_catchup = false;
        let mut replay_span_vblanks = 2u8;
        let mut twins = false;
        let mut out = Vec::new();
        for &gap in gaps {
            for _ in 1..gap {
                refreshes += 1;
                let elapsed = refreshes - new_at;
                if elapsed > 2 && pace_idle_disarms_twins(elapsed, last_gap) {
                    steady_gap = 0;
                    prev_was_catchup = false;
                    twins = false;
                }
            }
            refreshes += 1;
            let actual_gap = refreshes - new_at;
            assert_eq!(actual_gap, gap);
            let prev_gap = std::mem::replace(&mut last_gap, actual_gap);
            let was_catchup = prev_was_catchup;
            if actual_gap == prev_gap && (actual_gap == 1 || actual_gap == 2) {
                steady_gap = actual_gap;
            }
            prev_was_catchup = actual_gap == 1 && prev_gap == 3 && steady_gap == 2;
            new_at = refreshes;
            let keep_twins = pace_keep_twins(actual_gap, prev_gap, true);
            let committed = pace_replay_gap_ok(actual_gap, prev_gap, steady_gap, was_catchup) && twins;
            if committed {
                replay_span_vblanks = actual_gap as u8;
            }
            if !keep_twins {
                steady_gap = 0;
                prev_was_catchup = false;
            }
            twins = keep_twins;
            out.push((committed, twins, replay_span_vblanks));
        }
        out
    }

    #[test]
    fn steady_60hz_replay_commits_with_1_vblank_span() {
        let res = simulate_replay_gaps(&[1, 1, 1, 1]);
        let committed: Vec<bool> = res.iter().map(|&(c, _, _)| c).collect();
        let twins: Vec<bool> = res.iter().map(|&(_, t, _)| t).collect();
        let spans: Vec<u8> = res.iter().map(|&(_, _, s)| s).collect();
        assert_eq!(committed, vec![false, true, true, true]);
        assert_eq!(twins, vec![true, true, true, true]);
        assert_eq!(spans[1..], [1, 1, 1]);
    }

    #[test]
    fn isolated_60hz_dip_skips_commit_and_recovers_on_next_1() {
        let res = simulate_replay_gaps(&[1, 1, 2, 1, 1]);
        let committed: Vec<bool> = res.iter().map(|&(c, _, _)| c).collect();
        let twins: Vec<bool> = res.iter().map(|&(_, t, _)| t).collect();
        let spans: Vec<u8> = res.iter().map(|&(_, _, s)| s).collect();
        // Dip at index 2 must NOT commit a 2-vblank tape; index 3 recovers immediately at span 1.
        assert_eq!(committed, vec![false, true, false, true, true]);
        assert_eq!(twins, vec![true, true, true, true, true]);
        assert_eq!(spans[1..], [1, 1, 1, 1]);
    }

    #[test]
    fn transition_30hz_to_60hz_skips_mixed_frame_and_commits_on_second_1() {
        let res = simulate_replay_gaps(&[2, 2, 1, 1]);
        let committed: Vec<bool> = res.iter().map(|&(c, _, _)| c).collect();
        let twins: Vec<bool> = res.iter().map(|&(_, t, _)| t).collect();
        let spans: Vec<u8> = res.iter().map(|&(_, _, s)| s).collect();
        assert_eq!(committed, vec![false, true, false, true]);
        assert_eq!(twins, vec![true, true, true, true]);
        assert_eq!(spans, vec![2, 2, 2, 1]);
    }

    #[test]
    fn replay_30hz_isolated_gap_3_matches_existing_behavior() {
        let res = simulate_replay_gaps(&[2, 2, 3, 2, 2]);
        let committed: Vec<bool> = res.iter().map(|&(c, _, _)| c).collect();
        let twins: Vec<bool> = res.iter().map(|&(_, t, _)| t).collect();
        let spans: Vec<u8> = res.iter().map(|&(_, _, s)| s).collect();
        assert_eq!(committed, vec![false, true, false, true, true]);
        assert_eq!(twins, vec![true, true, true, true, true]);
        assert_eq!(spans, vec![2, 2, 2, 2, 2]);
    }

    #[test]
    fn isolated_gap_3_recovers_on_first_subsequent_gap_2_without_double_drop() {
        // Flip 0 (gap=2) warms up twins; Flip 1 (gap=2) smooth;
        // Flip 2 (gap=3) single dip -> not smooth, keeps twins armed;
        // Flip 3 (gap=2) IMMEDIATELY smooth (no double drop!);
        // Flip 4 (gap=2) smooth.
        let res = simulate_gaps(&[2, 2, 3, 2, 2]);
        let smooth: Vec<bool> = res.iter().map(|&(s, _)| s).collect();
        let twins: Vec<bool> = res.iter().map(|&(_, t)| t).collect();
        assert_eq!(smooth, vec![false, true, false, true, true]);
        assert_eq!(twins, vec![true, true, true, true, true]);
    }

    #[test]
    fn sustained_20fps_gap_3_disarms_twins_cleanly() {
        // Sustained 20 fps (`[2, 2, 3, 3, 3]`) disarms twins on the second consecutive gap=3.
        let res = simulate_gaps(&[2, 2, 3, 3, 3]);
        let smooth: Vec<bool> = res.iter().map(|&(s, _)| s).collect();
        let twins: Vec<bool> = res.iter().map(|&(_, t)| t).collect();
        assert_eq!(smooth, vec![false, true, false, false, false]);
        assert_eq!(twins, vec![true, true, true, false, false]);
    }

    #[test]
    fn missed_60hz_and_30hz_flips_clear_replay_ready_immediately() {
        // At 60 Hz (`span == 1`), a single missed flip (`elapsed == 1`) must
        // clear `replay_ready` right away instead of lingering at `t == 1.0`.
        assert!(pace_idle_clears_replay(1, 1));
        // At 30 Hz (`span == 2`), the first idle refresh (`elapsed == 1`) is
        // still inside the 2-VBlank span, while `elapsed == 2` is a missed flip.
        assert!(!pace_idle_clears_replay(1, 2));
        assert!(pace_idle_clears_replay(2, 2));
    }

    #[test]
    fn stale_steady_gap_cleared_across_load_screen() {
        // Steady 60 Hz `[1, 1]`, followed by a 10-VBlank load screen (`10`),
        // then a mixed `[2, 1]` pair: clearing `steady_gap` on disarm ensures
        // the trailing `1` does NOT falsely commit a mixed-frame tape.
        let res = simulate_replay_gaps(&[1, 1, 10, 2, 1]);
        let committed: Vec<bool> = res.iter().map(|&(c, _, _)| c).collect();
        let twins: Vec<bool> = res.iter().map(|&(_, t, _)| t).collect();
        assert_eq!(committed, vec![false, true, false, false, false]);
        assert_eq!(twins, vec![true, true, false, true, true]);
    }

    #[test]
    fn replay_30hz_catchup_recovers_on_first_normal_gap_2() {
        // Steady 30 Hz `[2, 2]`, single `[3, 1]` catch-up slip, then normal
        // `2`: the very first `2` after the catch-up commits without a double drop.
        let res = simulate_replay_gaps(&[2, 2, 3, 1, 2, 2]);
        let committed: Vec<bool> = res.iter().map(|&(c, _, _)| c).collect();
        let twins: Vec<bool> = res.iter().map(|&(_, t, _)| t).collect();
        let spans: Vec<u8> = res.iter().map(|&(_, _, s)| s).collect();
        assert_eq!(committed, vec![false, true, false, false, true, true]);
        assert_eq!(twins, vec![true, true, true, true, true, true]);
        assert_eq!(spans, vec![2, 2, 2, 2, 2, 2]);
    }

    #[test]
    #[ignore]
    fn real_rom_stereo_3d_replay_interpolation_verify() {
        let rom = std::env::var("ZAKURO_VERIFY_ROM").expect("set ZAKURO_VERIFY_ROM");
        let state_path = std::env::var("ZAKURO_VERIFY_STATE").expect("set ZAKURO_VERIFY_STATE");
        let data_dir = std::env::var_os("ZAKURO_DATA").map(std::path::PathBuf::from);
        let depth: f32 = std::env::var("ZAKURO_3D").ok().and_then(|v| v.parse().ok()).unwrap_or(2.0);
        let device = std::sync::Arc::new(zakuro_gpu::SharedDevice::new().expect("vulkan device"));
        let config = Config {
            hardware_renderer: true,
            interpolate: true,
            compile_aot: true,
            slider_3d: depth,
            data_dir,
            device: Some(device),
            ..Config::default()
        };
        let mut system = crate::loader::load(&rom, config).expect("load rom");
        let bytes = std::fs::read(&state_path).expect("read state");
        system.load_state(&bytes).expect("load state");
        system.set_interpolation_replay(true);

        let mut smooth_commits = 0u32;
        let mut replay_checks = 0u32;
        let mut left_drops = 0u32;
        let mut right_drops = 0u32;
        let mut last_epoch = 0u64;

        for _ in 0..120 {
            let outcome = system.run_frame();
            assert_eq!(outcome, FrameOutcome::Completed, "guest must not crash/svcBreak at 3D depth {depth}");
            let epoch = system.replay_epoch();
            if epoch != last_epoch && system.replay_ready() {
                last_epoch = epoch;
                smooth_commits += 1;
                assert!(system.draws_in_3d(), "KIU must draw stereo 3D at depth {depth}");
                for t in [0.25f32, 0.5, 0.75] {
                    assert!(system.prepare_replay(t), "prepare_replay({t}) must succeed on committed stereo frame");
                    replay_checks += 1;
                    let left_ref = system.screen_ref(zakuro_common::Screen::Top, false).expect("left screen_ref");
                    let right_ref = system.screen_ref(zakuro_common::Screen::Top, true).expect("right screen_ref");
                    if system.gpu.replay_image(left_ref).is_none() {
                        left_drops += 1;
                    }
                    if system.gpu.replay_image(right_ref).is_none() {
                        right_drops += 1;
                    }
                    assert!(system.gpu_screen(zakuro_common::Screen::Top).is_some());
                    assert!(system.gpu_right_eye().is_some());
                }
                system.clear_replay_showing();
            }
        }
        eprintln!(
            "STEREO REPLAY VERIFY (depth={depth}): smooth_commits={smooth_commits}, replay_checks={replay_checks}, left_drops={left_drops}, right_drops={right_drops}"
        );
        assert!(smooth_commits >= 50, "expected >= 50 smooth 30Hz stereo commits in 120 VBlanks, got {smooth_commits}");
        assert_eq!(left_drops, 0, "Left Eye must have ZERO replay_image == None drops");
        assert_eq!(right_drops, 0, "Right Eye must have ZERO replay_image == None drops");
    }
}

//! RecompLauncher Achievements (`RL_SESSION`, Format 1) IPC client and
//! Kid Icarus: Uprising save-commit achievement/leaderboard tracker.
//!
//! Desktop + Android only (`#[cfg(not(target_os = "horizon"))]`). When
//! `RL_SESSION` is unset or empty, [`Client`] is completely inert with zero
//! background threads and zero runtime overhead.

use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead, BufReader, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use zakuro_core::services::fs::SaveFsEvent;

/// Expected byte size of a Kid Icarus: Uprising save slot file (`01.SAV`–`03.SAV`).
pub const KIU_SAVE_SIZE: usize = 66_296; // 0x102F8

const TH_OFFSET: usize = 0x000C;
const TH_PANEL_COUNT: usize = 360; // 1-based Sroom_guide_001..Sroom_guide_360
const HEARTS_OFFSET: usize = 0x01E8;
const PALUTENA_OFFERING_OFFSET: usize = 0x01EC;
const VIRIDI_OFFERING_OFFSET: usize = 0x01F0;
const IDOLS_OFFSET: usize = 0x046C;
const IDOLS_COUNT: usize = 412; // 0x046C..0x0608
const LAST_SOLO_INTENSITY_OFFSET: usize = 0xFFE8; // f32 LE: ending intensity of last Solo Ch 1-25 run
const LAST_SOLO_CHAPTER_OFFSET: usize = 0xFFF4; // u32 LE: 0..24 chapter index of last Solo run
const LAST_SOLO_FLAGS_OFFSET: usize = 0xFFF8; // u8: bit 0 = cleared (1=clear, 0=fail/quit), bit 1 = valid
const CHAPTER_SCORES_OFFSET: usize = 0x10068;
const CHAPTER_INTENSITIES_OFFSET: usize = 0x100EC;
const SOLO_CHAPTERS_CLEARED_OFFSET: usize = 0x1020C; // u32 LE: +1 ONLY on Solo Ch 1-25 clear
const SOLO_9_0_CLEARS_OFFSET: usize = 0x10214; // u32 LE: +1 ONLY on Solo Ch 1-25 clear at >= 9.0
const CHAPTER_COUNT: usize = 25;

const CHANNEL_CAPACITY: usize = 256;
const PRESENCE_MIN_INTERVAL: Duration = Duration::from_secs(5);
const GAME_SLUG: &str = "uprisingrecompiled";

/// Returns whether a Treasure Hunt panel byte state represents a legitimate unlock.
///
/// Verified against `code.bin` (`0x002fc0ac`, `0x001ff928`, `0x0020022c`, `0x00202284`,
/// `0x001a3358`, `0x00201dd4`, and the completion checks at `0x002b5f7c`/`0x005b64f8`/
/// `0x0060f2ec`/`0x0060f480`):
/// - `0`: Locked (hidden)
/// - `1`: Legitimately unlocked in gameplay, reward not yet claimed on the board
/// - `2`: Legitimately unlocked and claimed (or previously Feathered `3` later earned legitimately)
/// - `3`: Unlocked with a Feather (`MenuStockroomBtWingPen`) — NOT legitimate
/// - `4`: Locked (hint revealed)
/// - `5`: Legitimately unlocked with deferred/pending weapon reward (treated identically to `1`/`2`)
#[inline]
pub fn is_th_legit_unlocked(state: u8) -> bool {
    matches!(state, 1 | 2 | 5)
}

#[derive(Debug, Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum Outbound<'a> {
    Hello {
        sdk: u32,
        console: &'static str,
        memory: bool,
        game: &'static str,
        version: &'a str,
    },
    Event {
        name: &'a str,
        frame: u64,
    },
    Lboard {
        id: u32,
        value: i64,
        frame: u64,
    },
    Presence {
        text: &'a str,
    },
    SaveLoaded {
        frame: u64,
    },
    Casual {
        reason: &'a str,
    },
}

fn serialize_message(msg: &Outbound<'_>) -> Option<String> {
    serde_json::to_string(msg).ok()
}

/// Formats a [`crate::discord::Activity`] into a concise single-line rich presence
/// string for RecompLauncher Achievements.
pub fn format_kiu_presence(activity: &crate::discord::Activity) -> String {
    match activity.state.as_deref() {
        Some(state) if !state.is_empty() && state != activity.details => {
            format!("{} — {state}", activity.details)
        }
        _ => activity.details.clone(),
    }
}

/// Non-blocking RecompLauncher Achievements IPC client (`RL_SESSION`, Format 1).
pub struct Client {
    tx: Option<SyncSender<String>>,
    active: Arc<AtomicBool>,
    last_presence: Option<String>,
    last_presence_sent: Option<Instant>,
    casual_reasons: HashSet<String>,
}

impl Client {
    /// Creates an inert client that performs no I/O and spawns no threads.
    pub fn disabled() -> Self {
        Self {
            tx: None,
            active: Arc::new(AtomicBool::new(false)),
            last_presence: None,
            last_presence_sent: None,
            casual_reasons: HashSet::new(),
        }
    }

    /// Resolves `RL_SESSION` from the Android launch intent bridge (if present) or
    /// the process environment, connecting with the current Uprising Recompiled version.
    pub fn from_env() -> Self {
        let session = crate::android_bridge::rl_session()
            .or_else(|| std::env::var("RL_SESSION").ok());
        Self::connect(session, crate::updater::current_version())
    }

    /// Connects to an explicit `RL_SESSION` endpoint with the given app version string.
    /// Returns an inert client if `session` is `None` or blank.
    pub fn connect(session: Option<String>, version: String) -> Self {
        let Some(session) = session.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()) else {
            return Self::disabled();
        };
        let active = Arc::new(AtomicBool::new(true));
        let worker_active = Arc::clone(&active);
        let (tx, rx) = mpsc::sync_channel::<String>(CHANNEL_CAPACITY);
        match std::thread::Builder::new()
            .name("zakuro-recomp-ach".into())
            .spawn(move || run_worker(session, version, rx, worker_active))
        {
            Ok(_) => Self {
                tx: Some(tx),
                active,
                last_presence: None,
                last_presence_sent: None,
                casual_reasons: HashSet::new(),
            },
            Err(err) => {
                log::warn!("recomp_ach: failed to spawn worker thread: {err}");
                Self::disabled()
            }
        }
    }

    /// Returns `true` while an active `RL_SESSION` connection is configured and alive.
    pub fn is_active(&self) -> bool {
        self.tx.is_some() && self.active.load(Ordering::Relaxed)
    }

    fn send_json(&self, msg: &Outbound<'_>) {
        if !self.is_active() {
            return;
        }
        let Some(tx) = &self.tx else { return };
        let Some(line) = serialize_message(msg) else { return };
        match tx.try_send(line) {
            Ok(()) => {}
            Err(mpsc::TrySendError::Full(_)) => {
                log::debug!("recomp_ach: outbound queue full, dropping message");
            }
            Err(mpsc::TrySendError::Disconnected(_)) => {
                self.active.store(false, Ordering::Relaxed);
            }
        }
    }

    /// Emits a named achievement event (`{"t":"event","name":...,"frame":N}`).
    pub fn event(&self, name: &str, frame: u64) {
        self.send_json(&Outbound::Event { name, frame });
    }

    /// Emits a leaderboard score submission (`{"t":"lboard","id":ID,"value":VAL,"frame":N}`).
    pub fn lboard(&self, id: u32, value: i64, frame: u64) {
        self.send_json(&Outbound::Lboard { id, value, frame });
    }

    /// Updates rich presence text (`{"t":"presence","text":...}`), throttled so it
    /// only sends when the text changes AND at least 5 seconds have elapsed since
    /// the last presence update.
    pub fn presence(&mut self, text: &str) {
        if !self.is_active() || text.is_empty() {
            return;
        }
        if self.last_presence.as_deref() == Some(text) {
            return;
        }
        if self
            .last_presence_sent
            .is_some_and(|sent| sent.elapsed() < PRESENCE_MIN_INTERVAL)
        {
            return;
        }
        self.last_presence = Some(text.to_owned());
        self.last_presence_sent = Some(Instant::now());
        self.send_json(&Outbound::Presence { text });
    }

    /// Notifies RecompLauncher that an in-game save slot was loaded (`{"t":"save_loaded","frame":N}`).
    pub fn save_loaded(&self, frame: u64) {
        self.send_json(&Outbound::SaveLoaded { frame });
    }

    /// Downgrades the session to casual mode for the given reason (`{"t":"casual","reason":...}`),
    /// deduplicated per reason per session.
    pub fn casual(&mut self, reason: &str) {
        if !self.is_active() || reason.is_empty() {
            return;
        }
        if !self.casual_reasons.insert(reason.to_owned()) {
            return;
        }
        self.send_json(&Outbound::Casual { reason });
    }
}

enum Transport {
    Tcp(TcpStream),
    #[cfg(unix)]
    Unix(UnixStream),
    #[cfg(windows)]
    Pipe(std::fs::File),
}

impl Transport {
    fn connect(session: &str) -> io::Result<Self> {
        if let Some(rest) = session.strip_prefix("tcp:") {
            let (port_str, key) = rest.split_once(':').ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "invalid tcp RL_SESSION format")
            })?;
            let port: u16 = port_str.parse().map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidInput, "invalid tcp RL_SESSION port")
            })?;
            if key.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "empty tcp RL_SESSION key",
                ));
            }
            let addr = SocketAddr::from(([127, 0, 0, 1], port));
            let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
            let _ = stream.set_nodelay(true);
            stream.write_all(key.as_bytes())?;
            stream.write_all(b"\n")?;
            stream.flush()?;
            if let Ok(reader) = stream.try_clone() {
                spawn_reader_thread(reader);
            }
            return Ok(Transport::Tcp(stream));
        }

        #[cfg(unix)]
        {
            let stream = UnixStream::connect(session)?;
            if let Ok(reader) = stream.try_clone() {
                spawn_reader_thread(reader);
            }
            Ok(Transport::Unix(stream))
        }

        #[cfg(windows)]
        {
            let pipe = connect_windows_pipe(session)?;
            Ok(Transport::Pipe(pipe))
        }

        #[cfg(not(any(unix, windows)))]
        {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "unsupported RL_SESSION transport on this platform",
            ))
        }
    }

    fn write_line(&mut self, line: &str) -> io::Result<()> {
        let mut bytes = Vec::with_capacity(line.len() + 1);
        bytes.extend_from_slice(line.as_bytes());
        bytes.push(b'\n');
        match self {
            Transport::Tcp(s) => {
                s.write_all(&bytes)?;
                s.flush()
            }
            #[cfg(unix)]
            Transport::Unix(s) => {
                s.write_all(&bytes)?;
                s.flush()
            }
            #[cfg(windows)]
            Transport::Pipe(f) => {
                drain_windows_pipe(f);
                f.write_all(&bytes)?;
                f.flush()
            }
        }
    }

    fn poll_drain(&mut self) {
        #[cfg(windows)]
        if let Transport::Pipe(f) = self {
            drain_windows_pipe(f);
        }
    }

    fn shutdown(self) {
        match self {
            Transport::Tcp(s) => {
                let _ = s.shutdown(Shutdown::Both);
            }
            #[cfg(unix)]
            Transport::Unix(s) => {
                let _ = s.shutdown(Shutdown::Both);
            }
            #[cfg(windows)]
            Transport::Pipe(_) => {}
        }
    }
}

fn spawn_reader_thread<R: io::Read + Send + 'static>(reader: R) {
    let _ = std::thread::Builder::new()
        .name("zakuro-recomp-ach-rx".into())
        .spawn(move || {
            let mut buf = BufReader::new(reader);
            let mut line = String::new();
            loop {
                line.clear();
                match buf.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let trimmed = line.trim();
                        if !trimmed.is_empty() {
                            log::debug!("recomp_ach: rx {trimmed}");
                        }
                    }
                }
            }
        });
}

#[cfg(windows)]
fn connect_windows_pipe(session: &str) -> io::Result<std::fs::File> {
    use std::os::windows::ffi::OsStrExt;

    const ERROR_FILE_NOT_FOUND: i32 = 2;
    const ERROR_PIPE_BUSY: i32 = 231;

    unsafe extern "system" {
        fn WaitNamedPipeW(lp_named_pipe_name: *const u16, n_time_out: u32) -> i32;
    }

    let wide_name: Vec<u16> = std::ffi::OsStr::new(session)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let deadline = Instant::now() + Duration::from_secs(2);

    loop {
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(session)
        {
            Ok(pipe) => return Ok(pipe),
            Err(err) => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(err);
                }
                match err.raw_os_error() {
                    Some(ERROR_PIPE_BUSY) => {
                        let wait_ms = remaining.as_millis().min(250) as u32;
                        let ok = unsafe { WaitNamedPipeW(wide_name.as_ptr(), wait_ms.max(1)) };
                        if ok == 0 {
                            std::thread::sleep(Duration::from_millis(10));
                        }
                    }
                    Some(ERROR_FILE_NOT_FOUND) => {
                        // RecompLauncher briefly recreates the named pipe server instance
                        // between disconnect and reconnect (e.g. after Save Import).
                        std::thread::sleep(Duration::from_millis(25).min(remaining));
                    }
                    _ => return Err(err),
                }
            }
        }
    }
}

#[cfg(windows)]
fn drain_windows_pipe(file: &mut std::fs::File) {
    use std::os::windows::io::AsRawHandle;

    unsafe extern "system" {
        fn PeekNamedPipe(
            h_named_pipe: *mut std::ffi::c_void,
            lp_buffer: *mut std::ffi::c_void,
            n_buffer_size: u32,
            lp_bytes_read: *mut u32,
            lp_total_bytes_avail: *mut u32,
            lp_bytes_left_this_message: *mut u32,
        ) -> i32;
    }

    let mut avail: u32 = 0;
    let ok = unsafe {
        PeekNamedPipe(
            file.as_raw_handle(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            &mut avail,
            std::ptr::null_mut(),
        )
    };
    if ok != 0 && avail > 0 {
        let mut buf = [0u8; 512];
        let mut left = avail as usize;
        while left > 0 {
            let want = left.min(buf.len());
            match io::Read::read(file, &mut buf[..want]) {
                Ok(0) | Err(_) => break,
                Ok(n) => left = left.saturating_sub(n),
            }
        }
    }
}

fn run_worker(session: String, version: String, rx: Receiver<String>, active: Arc<AtomicBool>) {
    let mut transport = match Transport::connect(&session) {
        Ok(t) => t,
        Err(err) => {
            log::warn!("recomp_ach: could not connect to RL_SESSION: {err}");
            active.store(false, Ordering::Relaxed);
            return;
        }
    };

    let hello = Outbound::Hello {
        sdk: 1,
        console: "3ds",
        memory: false,
        game: GAME_SLUG,
        version: &version,
    };
    if let Some(hello_line) = serialize_message(&hello) {
        if let Err(err) = transport.write_line(&hello_line) {
            log::info!("recomp_ach: handshake failed ({err}), shutting down");
            active.store(false, Ordering::Relaxed);
            transport.shutdown();
            return;
        }
    }
    log::info!("recomp_ach: connected (game={GAME_SLUG}, version={version})");

    loop {
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(line) => {
                if let Err(err) = transport.write_line(&line) {
                    log::info!("recomp_ach: connection closed ({err})");
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                transport.poll_drain();
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }

    active.store(false, Ordering::Relaxed);
    transport.shutdown();
}

/// Parsed snapshot of a 66,296-byte (`0x102F8`) Kid Icarus: Uprising save slot.
#[derive(Debug, Clone, PartialEq)]
pub struct KiuSaveSnapshot {
    pub th_panels: [u8; TH_PANEL_COUNT],
    pub hearts: i32,
    pub palutena_offering: i32,
    pub viridi_offering: i32,
    pub idols_owned: usize,
    pub chapter_scores: [i32; CHAPTER_COUNT],
    pub chapter_intensities: [f32; CHAPTER_COUNT],
    pub solo_chapters_cleared: u32,
    pub solo_9_0_clears: u32,
    pub last_solo_chapter: u32,
    pub last_solo_intensity: f32,
    pub last_solo_flags: u8,
}

impl KiuSaveSnapshot {
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != KIU_SAVE_SIZE {
            return None;
        }
        let mut th_panels = [0u8; TH_PANEL_COUNT];
        th_panels.copy_from_slice(&bytes[TH_OFFSET..TH_OFFSET + TH_PANEL_COUNT]);

        let hearts = read_i32_le(bytes, HEARTS_OFFSET);
        let palutena_offering = read_i32_le(bytes, PALUTENA_OFFERING_OFFSET);
        let viridi_offering = read_i32_le(bytes, VIRIDI_OFFERING_OFFSET);
        let idols_owned = bytes[IDOLS_OFFSET..IDOLS_OFFSET + IDOLS_COUNT]
            .iter()
            .filter(|&&b| b > 0)
            .count();

        let mut chapter_scores = [0i32; CHAPTER_COUNT];
        let mut chapter_intensities = [0f32; CHAPTER_COUNT];
        for ch in 0..CHAPTER_COUNT {
            chapter_scores[ch] = read_i32_le(bytes, CHAPTER_SCORES_OFFSET + ch * 4);
            chapter_intensities[ch] = read_f32_le(bytes, CHAPTER_INTENSITIES_OFFSET + ch * 4);
        }

        let solo_chapters_cleared = read_u32_le(bytes, SOLO_CHAPTERS_CLEARED_OFFSET);
        let solo_9_0_clears = read_u32_le(bytes, SOLO_9_0_CLEARS_OFFSET);
        let last_solo_chapter = read_u32_le(bytes, LAST_SOLO_CHAPTER_OFFSET);
        let last_solo_intensity = read_f32_le(bytes, LAST_SOLO_INTENSITY_OFFSET);
        let last_solo_flags = bytes[LAST_SOLO_FLAGS_OFFSET];

        Some(Self {
            th_panels,
            hearts,
            palutena_offering,
            viridi_offering,
            idols_owned,
            chapter_scores,
            chapter_intensities,
            solo_chapters_cleared,
            solo_9_0_clears,
            last_solo_chapter,
            last_solo_intensity,
            last_solo_flags,
        })
    }

    fn total_legit_count(&self) -> usize {
        self.th_panels
            .iter()
            .filter(|&&b| is_th_legit_unlocked(b))
            .count()
    }

    fn chapters_9_0_count(&self) -> usize {
        self.chapter_intensities
            .iter()
            .filter(|&&v| v.is_finite() && v >= 8.99)
            .count()
    }
}

#[inline]
fn read_i32_le(bytes: &[u8], offset: usize) -> i32 {
    i32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

#[inline]
fn read_u32_le(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

#[inline]
fn read_f32_le(bytes: &[u8], offset: usize) -> f32 {
    f32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

/// Output of processing a single [`SaveFsEvent`]: the parsed snapshot (for live
/// read-only progress display), any newly-triggered live achievement events
/// (always empty on `ReadSlot` and on unseeded first commits), and an optional
/// `(chapter_1_based, ending_intensity)` when this commit cleared a Solo chapter.
#[derive(Debug, Clone)]
pub struct TrackerUpdate {
    pub snapshot: KiuSaveSnapshot,
    pub unlocked_events: Vec<String>,
    pub cleared_chapter: Option<(u32, f32)>,
}

/// Tracks per-slot baselines of Kid Icarus: Uprising save files (`01.SAV`–`03.SAV`)
/// and emits only live positive transitions on save commits.
#[derive(Debug, Default)]
pub struct KiuSaveTracker {
    baselines: HashMap<PathBuf, KiuSaveSnapshot>,
}

impl KiuSaveTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Processes a single [`SaveFsEvent`] drained from `fs:USER`, forwarding
    /// events to RecompLauncher (`client`) and returning any snapshot/unlocks
    /// for the local standalone achievement store & toast queue.
    pub fn handle_event(
        &mut self,
        event: SaveFsEvent,
        frame: u64,
        client: &Client,
    ) -> Option<TrackerUpdate> {
        match event {
            SaveFsEvent::ReadSlot(path) => {
                let bytes = std::fs::read(&path).ok()?;
                let snap = KiuSaveSnapshot::parse(&bytes)?;
                self.on_read_snapshot(&path, snap.clone(), frame, client);
                Some(TrackerUpdate {
                    snapshot: snap,
                    unlocked_events: Vec::new(),
                    cleared_chapter: None,
                })
            }
            SaveFsEvent::CommittedSlot(path) => {
                let bytes = std::fs::read(&path).ok()?;
                let snap = KiuSaveSnapshot::parse(&bytes)?;
                let (unlocked_events, cleared_chapter) =
                    self.on_commit_snapshot_with_clear(&path, snap.clone(), frame, client);
                Some(TrackerUpdate {
                    snapshot: snap,
                    unlocked_events,
                    cleared_chapter,
                })
            }
        }
    }

    /// Seeds the baseline snapshot on save load without emitting any retroactive unlocks.
    pub fn on_read_snapshot(
        &mut self,
        slot: &Path,
        snap: KiuSaveSnapshot,
        frame: u64,
        client: &Client,
    ) {
        self.baselines.insert(slot.to_path_buf(), snap);
        client.save_loaded(frame);
    }

    /// Compares a newly committed save slot against its stored baseline, updating
    /// the baseline and emitting only live positive transitions. Returns the list
    /// of event names emitted for this commit.
    #[cfg(test)]
    pub fn on_commit_snapshot(
        &mut self,
        slot: &Path,
        new: KiuSaveSnapshot,
        frame: u64,
        client: &Client,
    ) -> Vec<String> {
        self.on_commit_snapshot_with_clear(slot, new, frame, client).0
    }

    fn on_commit_snapshot_with_clear(
        &mut self,
        slot: &Path,
        new: KiuSaveSnapshot,
        frame: u64,
        client: &Client,
    ) -> (Vec<String>, Option<(u32, f32)>) {
        let Some(old) = self.baselines.insert(slot.to_path_buf(), new.clone()) else {
            return (Vec::new(), None);
        };

        let mut emitted = Vec::new();
        let mut cleared_chapter = None;
        let mut seen = HashSet::new();
        let mut emit_event = |name: String| {
            if seen.insert(name.clone()) {
                client.event(&name, frame);
                emitted.push(name);
            }
        };

        // 1a. Live Solo chapter replay/clear detection via `code.bin`-verified clear-only
        // counters (`0x1020C` / `0x10214`) + Last Solo Run record (`0xFFF4` / `0xFFE8` / `0xFFF8`).
        // This lets players earn chapter clears & 9.0 clears live even when replaying on an
        // already-completed save file, while never firing on save load, game over, quit, or menus.
        if new.solo_chapters_cleared > old.solo_chapters_cleared
            && (new.last_solo_flags & 0x01) != 0
            && (new.last_solo_chapter as usize) < CHAPTER_COUNT
        {
            let ch = new.last_solo_chapter as usize;
            cleared_chapter = Some((new.last_solo_chapter + 1, new.last_solo_intensity));
            emit_event(format!("ch{:02}_clear", ch + 1));
            if new.solo_9_0_clears > old.solo_9_0_clears
                && new.last_solo_intensity.is_finite()
                && new.last_solo_intensity >= 8.99
            {
                emit_event(format!("ch{:02}_intensity_9", ch + 1));
            }
        }

        // 1b. Per-chapter max-intensity transitions (fresh-save fallback, deduplicated above)
        for ch in 0..CHAPTER_COUNT {
            let old_int = old.chapter_intensities[ch];
            let new_int = new.chapter_intensities[ch];
            let old_cleared = old_int.is_finite() && old_int > 0.0;
            let new_cleared = new_int.is_finite() && new_int > 0.0;
            if !old_cleared && new_cleared {
                emit_event(format!("ch{:02}_clear", ch + 1));
            }
            let old_9 = old_int.is_finite() && old_int >= 8.99;
            let new_9 = new_int.is_finite() && new_int >= 8.99;
            if !old_9 && new_9 {
                emit_event(format!("ch{:02}_intensity_9", ch + 1));
            }
        }

        // 2. All-chapter 9.0 milestone
        if old.chapters_9_0_count() < CHAPTER_COUNT && new.chapters_9_0_count() == CHAPTER_COUNT {
            emit_event("all_chapters_9_0".to_owned());
        }

        // 3. Individual Treasure Hunt panels (legitimate unlocks only — never Feather `3`).
        // Indexed 1:1 by 1-based `Sroom_guide_{id:03}` ID (`th_001`..`th_360`).
        for idx in 0..TH_PANEL_COUNT {
            if !is_th_legit_unlocked(old.th_panels[idx])
                && is_th_legit_unlocked(new.th_panels[idx])
            {
                let id = idx + 1;
                emit_event(format!("th_{id:03}"));
            }
        }

        // 4. Total legitimate Treasure Hunt milestones
        let old_total = old.total_legit_count();
        let new_total = new.total_legit_count();
        for milestone in [50usize, 100, 200, 300] {
            if old_total < milestone && new_total >= milestone {
                emit_event(format!("th_total_{milestone}"));
            }
        }

        // 5. Idol collection milestones
        for milestone in [50usize, 100, 200, 300] {
            if old.idols_owned < milestone && new.idols_owned >= milestone {
                emit_event(format!("idols_{milestone}"));
            }
        }

        // 6. Hearts & Offerings milestones
        const HUNDRED_K: i32 = 100_000;
        if old.hearts < HUNDRED_K && new.hearts >= HUNDRED_K {
            emit_event("hearts_100k".to_owned());
        }
        if old.palutena_offering < HUNDRED_K && new.palutena_offering >= HUNDRED_K {
            emit_event("palutena_offering_100k".to_owned());
        }
        if old.viridi_offering < HUNDRED_K && new.viridi_offering >= HUNDRED_K {
            emit_event("viridi_offering_100k".to_owned());
        }

        // 7. Chapter high-score leaderboards (IDs 1..=25)
        for ch in 0..CHAPTER_COUNT {
            let old_score = old.chapter_scores[ch];
            let new_score = new.chapter_scores[ch];
            if new_score > old_score && new_score > 0 {
                client.lboard((ch + 1) as u32, i64::from(new_score), frame);
            }
        }

        (emitted, cleared_chapter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    #[cfg(unix)]
    use std::os::unix::net::UnixListener;

    fn blank_save() -> Vec<u8> {
        vec![0u8; KIU_SAVE_SIZE]
    }

    fn set_i32(buf: &mut [u8], offset: usize, val: i32) {
        buf[offset..offset + 4].copy_from_slice(&val.to_le_bytes());
    }

    fn set_f32(buf: &mut [u8], offset: usize, val: f32) {
        buf[offset..offset + 4].copy_from_slice(&val.to_le_bytes());
    }

    fn set_chapter_score(buf: &mut [u8], ch_zero_based: usize, score: i32) {
        set_i32(buf, CHAPTER_SCORES_OFFSET + ch_zero_based * 4, score);
    }

    fn set_chapter_intensity(buf: &mut [u8], ch_zero_based: usize, intensity: f32) {
        set_f32(buf, CHAPTER_INTENSITIES_OFFSET + ch_zero_based * 4, intensity);
    }

    fn set_th_panel(buf: &mut [u8], idx: usize, state: u8) {
        buf[TH_OFFSET + idx] = state;
    }

    fn set_idols(buf: &mut [u8], count: usize) {
        for i in 0..IDOLS_COUNT {
            buf[IDOLS_OFFSET + i] = if i < count { 1 } else { 0 };
        }
    }

    fn collect_json_lines<R: BufRead>(mut reader: R) -> Vec<serde_json::Value> {
        let mut out = Vec::new();
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap_or(0) > 0 {
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                out.push(serde_json::from_str(trimmed).expect("valid JSON line"));
            }
            line.clear();
        }
        out
    }

    #[test]
    fn json_serialization_escapes_quotes_and_backslashes() {
        let line = serialize_message(&Outbound::Presence {
            text: r#"Chapter 5: "Pandora's" \ Path"#,
        })
        .unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(parsed["t"], "presence");
        assert_eq!(parsed["text"], r#"Chapter 5: "Pandora's" \ Path"#);

        let hello = serialize_message(&Outbound::Hello {
            sdk: 1,
            console: "3ds",
            memory: false,
            game: GAME_SLUG,
            version: "0.3.8",
        })
        .unwrap();
        let parsed_hello: serde_json::Value = serde_json::from_str(&hello).unwrap();
        assert_eq!(parsed_hello["t"], "hello");
        assert_eq!(parsed_hello["sdk"], 1);
        assert_eq!(parsed_hello["console"], "3ds");
        assert_eq!(parsed_hello["memory"], false);
        assert_eq!(parsed_hello["game"], "uprisingrecompiled");
        assert_eq!(parsed_hello["version"], "0.3.8");
    }

    #[test]
    fn format_kiu_presence_avoids_duplication() {
        let a = crate::discord::Activity {
            details: "Solo Mode".into(),
            state: Some("Solo Mode".into()),
            since: 0,
        };
        assert_eq!(format_kiu_presence(&a), "Solo Mode");

        let b = crate::discord::Activity {
            details: "Chapter 1: That Burning Town".into(),
            state: Some("Air Battle".into()),
            since: 0,
        };
        assert_eq!(
            format_kiu_presence(&b),
            "Chapter 1: That Burning Town — Air Battle"
        );
    }

    #[test]
    fn tcp_handshake_and_full_message_roundtrip() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let session = format!("tcp:{port}:secret_key_123");

        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut key_line = String::new();
            reader.read_line(&mut key_line).unwrap();
            // Send a quiet message back to confirm inbound draining works.
            let _ = stream.write_all(b"{\"t\":\"quiet\"}\n");
            let _ = stream.flush();

            let mut msgs = Vec::new();
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap_or(0) > 0 {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    msgs.push(serde_json::from_str::<serde_json::Value>(trimmed).unwrap());
                }
                line.clear();
            }
            (key_line, msgs)
        });

        {
            let mut client = Client::connect(Some(session), "0.3.8".into());
            assert!(client.is_active());
            client.save_loaded(10);
            client.event("ch01_clear", 20);
            client.lboard(1, 250_000, 30);
            client.presence("Chapter 1: That Burning Town — Air Battle");
            // Throttled: immediate second presence change within 5s is suppressed.
            client.presence("Chapter 1: That Burning Town — Land Battle");
            client.casual("cheats");
            // Deduplicated: duplicate reason is suppressed.
            client.casual("cheats");
            client.casual("save_state");
            // Drop closes the connection cleanly so server reader sees EOF.
        }

        let (key_line, msgs) = server.join().unwrap();
        assert_eq!(key_line, "secret_key_123\n");
        assert_eq!(msgs.len(), 7, "messages received: {msgs:?}");
        assert_eq!(msgs[0]["t"], "hello");
        assert_eq!(msgs[0]["version"], "0.3.8");
        assert_eq!(msgs[0]["game"], "uprisingrecompiled");
        assert_eq!(msgs[0]["console"], "3ds");
        assert_eq!(msgs[0]["memory"], false);
        assert_eq!(msgs[1], serde_json::json!({"t":"save_loaded","frame":10}));
        assert_eq!(
            msgs[2],
            serde_json::json!({"t":"event","name":"ch01_clear","frame":20})
        );
        assert_eq!(
            msgs[3],
            serde_json::json!({"t":"lboard","id":1,"value":250000,"frame":30})
        );
        assert_eq!(
            msgs[4],
            serde_json::json!({"t":"presence","text":"Chapter 1: That Burning Town — Air Battle"})
        );
        assert_eq!(
            msgs[5],
            serde_json::json!({"t":"casual","reason":"cheats"})
        );
        assert_eq!(
            msgs[6],
            serde_json::json!({"t":"casual","reason":"save_state"})
        );
    }

    #[test]
    fn casual_dedups_per_reason_but_allows_distinct_reasons() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let session = format!("tcp:{port}:key42");

        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut reader = BufReader::new(stream);
            let mut key = String::new();
            reader.read_line(&mut key).unwrap();
            collect_json_lines(reader)
        });

        {
            let mut client = Client::connect(Some(session), "0.3.8".into());
            client.casual("cheats");
            client.casual("cheats");
            client.casual("save_state");
            client.casual("save_state");
        }

        let msgs = server.join().unwrap();
        let casuals: Vec<_> = msgs
            .iter()
            .filter(|m| m["t"] == "casual")
            .map(|m| m["reason"].as_str().unwrap())
            .collect();
        assert_eq!(casuals, vec!["cheats", "save_state"]);
    }

    #[cfg(unix)]
    #[test]
    fn unix_socket_handshake_and_roundtrip() {
        let sock_path = std::env::temp_dir().join(format!(
            "zakuro_recomp_ach_test_{}_{}.sock",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_file(&sock_path);
        let listener = UnixListener::bind(&sock_path).unwrap();

        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            collect_json_lines(BufReader::new(stream))
        });

        {
            let mut client = Client::connect(
                Some(sock_path.to_string_lossy().into_owned()),
                "0.3.8".into(),
            );
            client.save_loaded(1);
            client.event("hearts_100k", 2);
            client.lboard(9, 404_381, 3);
            client.presence("Solo Mode");
            client.casual("save_state");
        }

        let msgs = server.join().unwrap();
        let _ = std::fs::remove_file(&sock_path);
        assert_eq!(msgs.len(), 6, "messages received: {msgs:?}");
        assert_eq!(msgs[0]["t"], "hello");
        assert_eq!(msgs[1]["t"], "save_loaded");
        assert_eq!(msgs[2], serde_json::json!({"t":"event","name":"hearts_100k","frame":2}));
        assert_eq!(msgs[3], serde_json::json!({"t":"lboard","id":9,"value":404381,"frame":3}));
        assert_eq!(msgs[4], serde_json::json!({"t":"presence","text":"Solo Mode"}));
        assert_eq!(msgs[5], serde_json::json!({"t":"casual","reason":"save_state"}));
    }

    fn run_tracker_scenario(f: impl FnOnce(&mut KiuSaveTracker, &Client)) -> Vec<serde_json::Value> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let session = format!("tcp:{port}:tracker_key");

        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut reader = BufReader::new(stream);
            let mut key = String::new();
            reader.read_line(&mut key).unwrap();
            collect_json_lines(reader)
        });

        {
            let client = Client::connect(Some(session), "0.3.8".into());
            let mut tracker = KiuSaveTracker::new();
            f(&mut tracker, &client);
        }

        let mut msgs = server.join().unwrap();
        // Drop the leading hello handshake so tests assert directly on tracker emissions.
        assert_eq!(msgs.first().and_then(|m| m["t"].as_str()), Some("hello"));
        msgs.remove(0);
        msgs
    }

    #[test]
    fn imported_completed_save_emits_only_save_loaded_and_zero_unlocks() {
        let mut completed = blank_save();
        for ch in 0..CHAPTER_COUNT {
            set_chapter_intensity(&mut completed, ch, 9.0);
            set_chapter_score(&mut completed, ch, 500_000);
        }
        for i in 0..TH_PANEL_COUNT {
            set_th_panel(&mut completed, i, 2);
        }
        set_idols(&mut completed, 400);
        set_i32(&mut completed, HEARTS_OFFSET, 999_999);
        set_i32(&mut completed, PALUTENA_OFFERING_OFFSET, 500_000);
        set_i32(&mut completed, VIRIDI_OFFERING_OFFSET, 500_000);

        let msgs = run_tracker_scenario(|tracker, client| {
            let slot = Path::new("/tmp/01.SAV");
            let snap = KiuSaveSnapshot::parse(&completed).unwrap();
            tracker.on_read_snapshot(slot, snap.clone(), 100, client);
            // Saving the same completed state with no new changes emits nothing.
            tracker.on_commit_snapshot(slot, snap, 200, client);
        });

        assert_eq!(msgs, vec![serde_json::json!({"t":"save_loaded","frame":100})]);
    }

    #[test]
    fn feather_unlock_never_emits_and_legit_unlocks_emit_once() {
        let mut s0 = blank_save();
        // Pre-seed 49 legit panels (indices 0..49) and index 49 (`Sroom_guide_050`) as hint (4),
        // index 50 (`Sroom_guide_051`) as locked (0), index 295 (`Sroom_guide_296`) as hint (4).
        for i in 0..49 {
            set_th_panel(&mut s0, i, 2);
        }
        set_th_panel(&mut s0, 49, 4);
        set_th_panel(&mut s0, 50, 0);
        set_th_panel(&mut s0, 295, 4);

        // Feather unlock on indices 49 (4->3) and 50 (0->3): MUST emit ZERO events!
        let mut s_feather = s0.clone();
        set_th_panel(&mut s_feather, 49, 3);
        set_th_panel(&mut s_feather, 50, 3);

        // Legitimate unlock on index 295 (4->1, unclaimed in gameplay):
        // MUST emit th_296 AND th_total_50!
        let mut s_legit_unclaimed = s_feather.clone();
        set_th_panel(&mut s_legit_unclaimed, 295, 1);

        // Claiming index 295 on board (1->5->2): NO duplicates!
        let mut s_claimed = s_legit_unclaimed.clone();
        set_th_panel(&mut s_claimed, 295, 5);
        let mut s_claimed2 = s_claimed.clone();
        set_th_panel(&mut s_claimed2, 295, 2);

        // Later legitimately earning previously-Feathered index 49 (3->2): emits th_050!
        let mut s_feather_redeemed = s_claimed2.clone();
        set_th_panel(&mut s_feather_redeemed, 49, 2);

        let msgs = run_tracker_scenario(|tracker, client| {
            let slot = Path::new("/tmp/01.SAV");
            tracker.on_read_snapshot(slot, KiuSaveSnapshot::parse(&s0).unwrap(), 1, client);
            tracker.on_commit_snapshot(slot, KiuSaveSnapshot::parse(&s_feather).unwrap(), 2, client);
            tracker.on_commit_snapshot(
                slot,
                KiuSaveSnapshot::parse(&s_legit_unclaimed).unwrap(),
                3,
                client,
            );
            tracker.on_commit_snapshot(slot, KiuSaveSnapshot::parse(&s_claimed).unwrap(), 4, client);
            tracker.on_commit_snapshot(
                slot,
                KiuSaveSnapshot::parse(&s_claimed2).unwrap(),
                5,
                client,
            );
            tracker.on_commit_snapshot(
                slot,
                KiuSaveSnapshot::parse(&s_feather_redeemed).unwrap(),
                6,
                client,
            );
        });

        assert_eq!(
            msgs,
            vec![
                serde_json::json!({"t":"save_loaded","frame":1}),
                serde_json::json!({"t":"event","name":"th_296","frame":3}),
                serde_json::json!({"t":"event","name":"th_total_50","frame":3}),
                serde_json::json!({"t":"event","name":"th_050","frame":6}),
            ]
        );
    }

    #[test]
    fn chapters_leaderboards_offerings_and_idols_transitions() {
        let mut s0 = blank_save();
        // Pre-seed ch 2..25 cleared at 9.0, ch 1 untouched, ch 2 score = 100_000, 49 idols.
        for ch in 1..CHAPTER_COUNT {
            set_chapter_intensity(&mut s0, ch, 9.0);
        }
        set_chapter_score(&mut s0, 1, 100_000);
        set_idols(&mut s0, 49);
        set_i32(&mut s0, HEARTS_OFFSET, 99_999);
        set_i32(&mut s0, PALUTENA_OFFERING_OFFSET, 99_999);
        set_i32(&mut s0, VIRIDI_OFFERING_OFFSET, 50_000);

        // Commit 1: clear Ch 1 at 5.0 with score 150_000, improve Ch 2 score to 250_000,
        // hit 50 idols, hit 100k hearts & Palutena offering.
        let mut s1 = s0.clone();
        set_chapter_intensity(&mut s1, 0, 5.0);
        set_chapter_score(&mut s1, 0, 150_000);
        set_chapter_score(&mut s1, 1, 250_000);
        set_idols(&mut s1, 50);
        set_i32(&mut s1, HEARTS_OFFSET, 100_000);
        set_i32(&mut s1, PALUTENA_OFFERING_OFFSET, 100_000);

        // Commit 2: clear Ch 1 at 9.0 (completes all_chapters_9_0!), hit 100k Viridi offering.
        let mut s2 = s1.clone();
        set_chapter_intensity(&mut s2, 0, 9.0);
        set_i32(&mut s2, VIRIDI_OFFERING_OFFSET, 120_000);

        let msgs = run_tracker_scenario(|tracker, client| {
            let slot = Path::new("/tmp/01.SAV");
            tracker.on_read_snapshot(slot, KiuSaveSnapshot::parse(&s0).unwrap(), 10, client);
            tracker.on_commit_snapshot(slot, KiuSaveSnapshot::parse(&s1).unwrap(), 20, client);
            tracker.on_commit_snapshot(slot, KiuSaveSnapshot::parse(&s2).unwrap(), 30, client);
        });

        assert_eq!(
            msgs,
            vec![
                serde_json::json!({"t":"save_loaded","frame":10}),
                serde_json::json!({"t":"event","name":"ch01_clear","frame":20}),
                serde_json::json!({"t":"event","name":"idols_50","frame":20}),
                serde_json::json!({"t":"event","name":"hearts_100k","frame":20}),
                serde_json::json!({"t":"event","name":"palutena_offering_100k","frame":20}),
                serde_json::json!({"t":"lboard","id":1,"value":150000,"frame":20}),
                serde_json::json!({"t":"lboard","id":2,"value":250000,"frame":20}),
                serde_json::json!({"t":"event","name":"ch01_intensity_9","frame":30}),
                serde_json::json!({"t":"event","name":"all_chapters_9_0","frame":30}),
                serde_json::json!({"t":"event","name":"viridi_offering_100k","frame":30}),
            ]
        );
    }

    #[test]
    fn handle_event_disk_roundtrip_sroom_ids_and_unseeded_commit() {
        let dir = std::env::temp_dir().join(format!(
            "zakuro_recomp_ach_disk_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let slot1 = dir.join("01.SAV");
        let slot2 = dir.join("02.SAV");

        let mut s1 = blank_save();
        // 98 legit panels (indices 0..98)
        for i in 0..98 {
            set_th_panel(&mut s1, i, 2);
        }
        std::fs::write(&slot1, &s1).unwrap();

        let mut s2_new = blank_save();
        set_chapter_intensity(&mut s2_new, 0, 5.0);
        std::fs::write(&slot2, &s2_new).unwrap();

        let msgs = run_tracker_scenario(|tracker, client| {
            // Unseeded commit on slot2 seeds baseline without emitting anything.
            tracker.handle_event(SaveFsEvent::CommittedSlot(slot2.clone()), 5, client);

            // Seed slot1 via ReadSlot.
            tracker.handle_event(SaveFsEvent::ReadSlot(slot1.clone()), 10, client);

            // Unlock Sroom_guide_154 (idx 153, 0->2) and Sroom_guide_360 (idx 359, 0->5):
            // total goes 98 -> 100 (triggers th_total_100!).
            let mut s1_next = s1.clone();
            set_th_panel(&mut s1_next, 153, 2);
            set_th_panel(&mut s1_next, 359, 5);
            std::fs::write(&slot1, &s1_next).unwrap();
            tracker.handle_event(SaveFsEvent::CommittedSlot(slot1.clone()), 25, client);
        });

        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            msgs,
            vec![
                serde_json::json!({"t":"save_loaded","frame":10}),
                serde_json::json!({"t":"event","name":"th_154","frame":25}),
                serde_json::json!({"t":"event","name":"th_360","frame":25}),
                serde_json::json!({"t":"event","name":"th_total_100","frame":25}),
            ]
        );
    }

    #[test]
    fn completed_save_replay_unlocks_chapter_and_9_0_without_false_positives() {
        let set_u32 = |buf: &mut [u8], off: usize, val: u32| {
            buf[off..off + 4].copy_from_slice(&val.to_le_bytes());
        };

        // Already-completed 100% save (all 25 chapters already cleared at 9.0, 106 total clears, 3 9.0 clears).
        let mut s0 = blank_save();
        for ch in 0..CHAPTER_COUNT {
            set_chapter_intensity(&mut s0, ch, 9.0);
        }
        set_u32(&mut s0, SOLO_CHAPTERS_CLEARED_OFFSET, 106);
        set_u32(&mut s0, SOLO_9_0_CLEARS_OFFSET, 3);
        set_u32(&mut s0, LAST_SOLO_CHAPTER_OFFSET, 0);
        set_f32(&mut s0, LAST_SOLO_INTENSITY_OFFSET, 5.0);
        s0[LAST_SOLO_FLAGS_OFFSET] = 0x03; // prior clear on record

        // Commit 1: Replay & clear Chapter 22 (idx 21) at Intensity 2.0 on the completed save.
        let mut s1 = s0.clone();
        set_u32(&mut s1, SOLO_CHAPTERS_CLEARED_OFFSET, 107);
        set_u32(&mut s1, LAST_SOLO_CHAPTER_OFFSET, 21);
        set_f32(&mut s1, LAST_SOLO_INTENSITY_OFFSET, 2.0);
        s1[LAST_SOLO_FLAGS_OFFSET] = 0x03;

        // Commit 2: Fail / quit Chapter 22 (total clears unchanged, cleared bit = 0).
        let mut s2 = s1.clone();
        set_u32(&mut s2, LAST_SOLO_CHAPTER_OFFSET, 21);
        set_f32(&mut s2, LAST_SOLO_INTENSITY_OFFSET, 9.0);
        s2[LAST_SOLO_FLAGS_OFFSET] = 0x02;

        // Commit 3: Replay & clear Chapter 22 at Intensity 9.0 on the already-9.0 save.
        let mut s3 = s2.clone();
        set_u32(&mut s3, SOLO_CHAPTERS_CLEARED_OFFSET, 108);
        set_u32(&mut s3, SOLO_9_0_CLEARS_OFFSET, 4);
        set_u32(&mut s3, LAST_SOLO_CHAPTER_OFFSET, 21);
        set_f32(&mut s3, LAST_SOLO_INTENSITY_OFFSET, 9.0);
        s3[LAST_SOLO_FLAGS_OFFSET] = 0x03;

        // Commit 4 (fresh slot): First-time clear of Chapter 1 at 9.0 updates BOTH counters & max intensity.
        // Must deduplicate so ch01_clear and ch01_intensity_9 are emitted exactly once each!
        let fresh0 = blank_save();
        let mut fresh1 = blank_save();
        set_chapter_intensity(&mut fresh1, 0, 9.0);
        set_u32(&mut fresh1, SOLO_CHAPTERS_CLEARED_OFFSET, 1);
        set_u32(&mut fresh1, SOLO_9_0_CLEARS_OFFSET, 1);
        set_u32(&mut fresh1, LAST_SOLO_CHAPTER_OFFSET, 0);
        set_f32(&mut fresh1, LAST_SOLO_INTENSITY_OFFSET, 9.0);
        fresh1[LAST_SOLO_FLAGS_OFFSET] = 0x03;

        let msgs = run_tracker_scenario(|tracker, client| {
            let slot1 = Path::new("/tmp/01.SAV");
            let slot2 = Path::new("/tmp/02.SAV");
            tracker.on_read_snapshot(slot1, KiuSaveSnapshot::parse(&s0).unwrap(), 10, client);
            tracker.on_commit_snapshot(slot1, KiuSaveSnapshot::parse(&s1).unwrap(), 20, client);
            tracker.on_commit_snapshot(slot1, KiuSaveSnapshot::parse(&s2).unwrap(), 30, client);
            tracker.on_commit_snapshot(slot1, KiuSaveSnapshot::parse(&s3).unwrap(), 40, client);

            tracker.on_read_snapshot(slot2, KiuSaveSnapshot::parse(&fresh0).unwrap(), 50, client);
            tracker.on_commit_snapshot(slot2, KiuSaveSnapshot::parse(&fresh1).unwrap(), 60, client);
        });

        assert_eq!(
            msgs,
            vec![
                serde_json::json!({"t":"save_loaded","frame":10}),
                serde_json::json!({"t":"event","name":"ch22_clear","frame":20}),
                // frame 30 (failed run) emits nothing!
                serde_json::json!({"t":"event","name":"ch22_clear","frame":40}),
                serde_json::json!({"t":"event","name":"ch22_intensity_9","frame":40}),
                serde_json::json!({"t":"save_loaded","frame":50}),
                serde_json::json!({"t":"event","name":"ch01_clear","frame":60}),
                serde_json::json!({"t":"event","name":"ch01_intensity_9","frame":60}),
            ]
        );
    }

    #[test]
    fn tracker_reports_cleared_chapter_and_intensity_only_on_live_clear() {
        let set_u32 = |buf: &mut [u8], offset: usize, val: u32| {
            buf[offset..offset + 4].copy_from_slice(&val.to_le_bytes());
        };
        let mut s0 = blank_save();
        set_u32(&mut s0, SOLO_CHAPTERS_CLEARED_OFFSET, 10);

        let mut s_fail = s0.clone();
        set_u32(&mut s_fail, LAST_SOLO_CHAPTER_OFFSET, 4);
        set_f32(&mut s_fail, LAST_SOLO_INTENSITY_OFFSET, 6.5);
        s_fail[LAST_SOLO_FLAGS_OFFSET] = 0x02;

        let mut s_clear = s_fail.clone();
        set_u32(&mut s_clear, SOLO_CHAPTERS_CLEARED_OFFSET, 11);
        set_u32(&mut s_clear, LAST_SOLO_CHAPTER_OFFSET, 4);
        set_f32(&mut s_clear, LAST_SOLO_INTENSITY_OFFSET, 7.3);
        s_clear[LAST_SOLO_FLAGS_OFFSET] = 0x03;

        let client = Client::disabled();
        let mut tracker = KiuSaveTracker::new();
        let slot = Path::new("/tmp/01.SAV");
        tracker.on_read_snapshot(slot, KiuSaveSnapshot::parse(&s0).unwrap(), 1, &client);

        let (_, fail_clear) = tracker.on_commit_snapshot_with_clear(
            slot,
            KiuSaveSnapshot::parse(&s_fail).unwrap(),
            2,
            &client,
        );
        assert_eq!(fail_clear, None);

        let (_, win_clear) = tracker.on_commit_snapshot_with_clear(
            slot,
            KiuSaveSnapshot::parse(&s_clear).unwrap(),
            3,
            &client,
        );
        assert_eq!(win_clear, Some((5, 7.3)));
    }
}

//! hands a frame to the display and gets the next swapchain image on a thread
//! of their own, so the thread drawing never waits in vkQueuePresentKHR or
//! vkAcquireNextImageKHR. Presenting can take most of a millisecond in the
//! driver (on Wayland it hands the image to the compositor there), which at
//! hundreds of frames a second was most of the time a frame took to show.
//!
//! The drawing thread records and submits; this thread only presents what was
//! submitted and acquires the image after it, so it touches nothing but the
//! swapchain, the queue (under the queue lock) and semaphores it is given.
//! The drawing thread no longer touches the swapchain while this thread is in
//! use: every acquire and present happens here.
//!
//! The semaphores the acquires signal come from a pool the presenter owns and
//! hands out round-robin. A semaphore is acquired with again only after the
//! submission that waited on it has finished: acquisition `k + POOL` follows
//! the present of acquisition `k + POOL - 1`, whose submission came after the
//! presenter waited for the fence of the submission `FRAMES_IN_FLIGHT` before
//! it, at or after acquisition `k`'s, as long as `POOL >= FRAMES_IN_FLIGHT + 2`.

use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use ash::vk;

/// how long an acquire waits at a time, so a stop or drain is seen while the
/// display holds every image (an occluded or hidden window on some compositors).
const ACQUIRE_SLICE_NS: u64 = 250_000_000;

/// maximum time `drain()` waits for the present thread to finish pending work
/// before giving up and letting the caller fall back to inline presentation.
const DRAIN_TIMEOUT: Duration = Duration::from_secs(2);

/// maximum time `Drop` waits for the present thread to exit before detaching,
/// preventing an indefinite hang on quit/resize if the driver wedges in WSI.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);

/// PCI vendor ID for NVIDIA GPUs, where the async present thread is enabled by
/// default on Linux and Windows.
const NVIDIA_VENDOR_ID: u32 = 0x10DE;

/// PCI vendor ID for AMD GPUs (used in unit tests).
#[cfg(test)]
const AMD_VENDOR_ID: u32 = 0x1002;

/// outcome of draining pending work from the present thread.
pub(super) struct DrainOutcome {
    /// an image acquired and not yet taken, whose semaphore is signalled.
    pub acquired: Option<Acquired>,
    /// true when the thread did not finish within [`DRAIN_TIMEOUT`].
    pub timed_out: bool,
}

/// an image the thread acquired, and the semaphore its acquire signals.
#[derive(Clone, Copy)]
pub(super) struct Acquired {
    pub index: u32,
    pub semaphore: vk::Semaphore,
    pub suboptimal: bool,
}

enum Command {
    /// acquire an image, signalling the semaphore.
    Acquire { swapchain: vk::SwapchainKHR, semaphore: vk::Semaphore },
    /// present an image once the semaphore is signalled, then acquire the
    /// next image with `next`.
    Present { swapchain: vk::SwapchainKHR, index: u32, wait: vk::Semaphore, next: vk::Semaphore },
}

#[derive(Default)]
struct State {
    /// commands sent and not yet done.
    pending: u32,
    /// the last image acquired, not yet taken.
    acquired: Option<Result<Acquired, vk::Result>>,
    /// a present found the swapchain out of date or suboptimal.
    stale: bool,
    /// a present failed otherwise.
    error: Option<vk::Result>,
    /// break out of an in-progress acquire wait during `drain()`.
    cancel_acquire: bool,
    stop: bool,
    /// set when the present thread exits its loop (even on unwind).
    exited: bool,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

pub(super) struct AsyncPresenter {
    sender: Option<mpsc::Sender<Command>>,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    /// set when `drain()` already timed out so `Drop` detaches immediately
    /// instead of sleeping a second time.
    detached: bool,
}

impl AsyncPresenter {
    /// whether the thread is used for this GPU/platform:
    /// - `ZAKURO_ASYNC_PRESENT=0|false|off` forces it off
    /// - `ZAKURO_ASYNC_PRESENT=1|true|on` forces it on
    /// - otherwise default-on on Linux + NVIDIA, Windows + NVIDIA, macOS, and Android,
    ///   and opt-in on AMD/Intel Linux and non-NVIDIA Windows (AMD, Intel Arc/iGPU).
    pub(super) fn wanted(vendor_id: u32) -> bool {
        let env = std::env::var("ZAKURO_ASYNC_PRESENT").ok();
        Self::wanted_for(
            env.as_deref(),
            cfg!(target_os = "linux"),
            cfg!(target_os = "windows"),
            cfg!(target_os = "macos"),
            cfg!(target_os = "android"),
            vendor_id,
        )
    }

    fn wanted_for(
        env_override: Option<&str>,
        is_linux: bool,
        is_windows: bool,
        is_macos: bool,
        is_android: bool,
        vendor_id: u32,
    ) -> bool {
        if let Some(raw) = env_override {
            match raw.trim().to_ascii_lowercase().as_str() {
                "0" | "false" | "off" | "no" => return false,
                "1" | "true" | "on" | "yes" => return true,
                _ => {}
            }
        }
        ((is_linux || is_windows) && vendor_id == NVIDIA_VENDOR_ID)
            || is_macos
            || is_android
    }

    pub(super) fn new(
        swapchain_device: ash::khr::swapchain::Device,
        queue: vk::Queue,
        queue_lock: Arc<Mutex<()>>,
    ) -> Result<AsyncPresenter, String> {
        let shared = Arc::new(Shared { state: Mutex::new(State::default()), changed: Condvar::new() });
        let (sender, receiver) = mpsc::channel::<Command>();
        let thread_shared = shared.clone();
        let thread = std::thread::Builder::new()
            .name("zakuro-present".into())
            .spawn(move || run(receiver, thread_shared, swapchain_device, queue, queue_lock))
            .map_err(|error| format!("could not start the present thread: {error}"))?;
        Ok(AsyncPresenter { sender: Some(sender), shared, thread: Some(thread), detached: false })
    }

    fn send(&self, command: Command) {
        self.shared.lock().pending += 1;
        if let Some(sender) = &self.sender {
            if sender.send(command).is_err() {
                // the thread is gone, nothing will come of it
                let mut state = self.shared.lock();
                state.pending -= 1;
                state.error.get_or_insert(vk::Result::ERROR_DEVICE_LOST);
            }
        }
    }

    /// acquires the first image of a swapchain, after it is made.
    pub(super) fn start(&self, swapchain: vk::SwapchainKHR, semaphore: vk::Semaphore) {
        self.send(Command::Acquire { swapchain, semaphore });
    }

    /// presents an image after its semaphore, and acquires the next with `next`.
    pub(super) fn present(&self, swapchain: vk::SwapchainKHR, index: u32, wait: vk::Semaphore, next: vk::Semaphore) {
        self.send(Command::Present { swapchain, index, wait, next });
    }

    /// the image acquired, waiting up to `timeout` for it. NOT_READY when
    /// nothing is being acquired, OUT_OF_DATE when a present found the
    /// swapchain stale, TIMEOUT when the wait ran out.
    pub(super) fn take_acquired(&self, timeout: Duration) -> Result<Acquired, vk::Result> {
        let mut state = self.shared.lock();
        let deadline = std::time::Instant::now() + timeout;
        loop {
            if let Some(acquired) = state.acquired.take() {
                return acquired;
            }
            if state.pending == 0 {
                return Err(if state.stale { vk::Result::ERROR_OUT_OF_DATE_KHR } else { vk::Result::NOT_READY });
            }
            let now = std::time::Instant::now();
            if now >= deadline {
                return Err(vk::Result::TIMEOUT);
            }
            state = self.shared.changed.wait_timeout(state, deadline - now).unwrap_or_else(|poisoned| poisoned.into_inner()).0;
        }
    }

    /// whether a present found the swapchain stale since the last call.
    pub(super) fn take_stale(&self) -> bool {
        std::mem::take(&mut self.shared.lock().stale)
    }

    /// a present's failure since the last call.
    pub(super) fn take_error(&self) -> Option<vk::Result> {
        self.shared.lock().error.take()
    }

    /// waits up to [`DRAIN_TIMEOUT`] for the thread to finish everything sent,
    /// cancelling any blocked acquire wait and giving back an image it acquired
    /// that was not taken (whose semaphore is signalled with nothing waiting on
    /// it yet). after a non-timed-out drain the swapchain and queue are the
    /// caller's alone until the next command.
    pub(super) fn drain(&mut self) -> DrainOutcome {
        let outcome = drain_shared(&self.shared, DRAIN_TIMEOUT);
        if outcome.timed_out {
            self.detached = true;
        }
        outcome
    }
}

fn drain_shared(shared: &Shared, timeout: Duration) -> DrainOutcome {
    let mut state = shared.lock();
    state.cancel_acquire = true;
    shared.changed.notify_all();
    let deadline = std::time::Instant::now() + timeout;
    let mut timed_out = false;
    while state.pending > 0 {
        let now = std::time::Instant::now();
        if now >= deadline {
            timed_out = true;
            break;
        }
        state = shared
            .changed
            .wait_timeout(state, deadline - now)
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .0;
    }
    if !timed_out {
        state.cancel_acquire = false;
        state.error = None;
    }
    state.stale = false;
    let acquired = if timed_out {
        None
    } else {
        match state.acquired.take() {
            Some(Ok(acquired)) => Some(acquired),
            _ => None,
        }
    };
    DrainOutcome { acquired, timed_out }
}

fn wait_for_exit(shared: &Shared, timeout: Duration) -> bool {
    let mut state = shared.lock();
    let deadline = std::time::Instant::now() + timeout;
    while !state.exited {
        let now = std::time::Instant::now();
        if now >= deadline {
            return false;
        }
        state = shared
            .changed
            .wait_timeout(state, deadline - now)
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .0;
    }
    true
}

impl Drop for AsyncPresenter {
    fn drop(&mut self) {
        {
            let mut state = self.shared.lock();
            state.stop = true;
            state.cancel_acquire = true;
        }
        self.shared.changed.notify_all();
        // closing the channel ends the thread's loop
        self.sender = None;
        if let Some(thread) = self.thread.take() {
            if !self.detached && wait_for_exit(&self.shared, SHUTDOWN_TIMEOUT) {
                let _ = thread.join();
            } else if !self.detached {
                log::warn!(
                    "present thread did not stop within {:?}; detaching to avoid hanging shutdown",
                    SHUTDOWN_TIMEOUT
                );
            }
        }
    }
}

struct ExitGuard<'a>(&'a Shared);

impl Drop for ExitGuard<'_> {
    fn drop(&mut self) {
        self.0.lock().exited = true;
        self.0.changed.notify_all();
    }
}

fn run(
    receiver: mpsc::Receiver<Command>,
    shared: Arc<Shared>,
    swapchain_device: ash::khr::swapchain::Device,
    queue: vk::Queue,
    queue_lock: Arc<Mutex<()>>,
) {
    let _exit_guard = ExitGuard(&shared);
    let acquire = |swapchain: vk::SwapchainKHR, semaphore: vk::Semaphore| -> Option<Result<Acquired, vk::Result>> {
        loop {
            {
                let state = shared.lock();
                if state.stop || state.cancel_acquire {
                    return None;
                }
            }
            // SAFETY: the swapchain is this thread's alone while commands are
            // pending, the semaphore is unsignalled with nothing pending on it
            let result = unsafe { swapchain_device.acquire_next_image(swapchain, ACQUIRE_SLICE_NS, semaphore, vk::Fence::null()) };
            match result {
                Err(vk::Result::TIMEOUT | vk::Result::NOT_READY) => {
                    let state = shared.lock();
                    if state.stop || state.cancel_acquire {
                        return None;
                    }
                }
                Ok((index, suboptimal)) => return Some(Ok(Acquired { index, semaphore, suboptimal })),
                Err(error) => return Some(Err(error)),
            }
        }
    };
    for command in receiver {
        let acquired = match command {
            Command::Acquire { swapchain, semaphore } => acquire(swapchain, semaphore),
            Command::Present { swapchain, index, wait, next } => {
                let waits = [wait];
                let swapchains = [swapchain];
                let indices = [index];
                let info = vk::PresentInfoKHR::default().wait_semaphores(&waits).swapchains(&swapchains).image_indices(&indices);
                let result = {
                    let _queue = queue_lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                    // SAFETY: the queue is held, the image was acquired and its
                    // rendering submitted to signal `wait`
                    unsafe { swapchain_device.queue_present(queue, &info) }
                };
                let skip_acquire = {
                    let mut state = shared.lock();
                    match result {
                        Ok(false) => {}
                        // On Android landscape we intentionally use `IDENTITY` pre-transform so
                        // SurfaceFlinger handles rotation, which causes `vkQueuePresentKHR` to
                        // return `VK_SUBOPTIMAL_KHR` (`Ok(true)`) on every frame; rebuilding the
                        // swapchain on `Ok(true)` would cause an infinite rebuild loop.
                        Ok(true) if cfg!(target_os = "android") => {}
                        Ok(true) | Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => state.stale = true,
                        Err(error) => {
                            state.error.get_or_insert(error);
                        }
                    }
                    state.stale || state.error.is_some() || state.stop || state.cancel_acquire
                };
                // the swapchain is remade before the next frame when stale, and
                // we do not start a fresh acquire while draining or stopping
                if skip_acquire { None } else { acquire(swapchain, next) }
            }
        };
        let mut state = shared.lock();
        if let Some(acquired) = acquired {
            state.acquired = Some(acquired);
        }
        state.pending -= 1;
        drop(state);
        shared.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wanted_defaults_on_for_nvidia_macos_and_android() {
        // Linux + NVIDIA: default on unless explicitly disabled
        assert!(AsyncPresenter::wanted_for(None, true, false, false, false, NVIDIA_VENDOR_ID));
        assert!(!AsyncPresenter::wanted_for(Some("0"), true, false, false, false, NVIDIA_VENDOR_ID));
        assert!(!AsyncPresenter::wanted_for(Some("false"), true, false, false, false, NVIDIA_VENDOR_ID));

        // Linux + AMD / Intel: opt-in by default
        assert!(!AsyncPresenter::wanted_for(None, true, false, false, false, AMD_VENDOR_ID));
        assert!(!AsyncPresenter::wanted_for(None, true, false, false, false, 0x8086));

        // Windows + NVIDIA: default on unless explicitly disabled
        assert!(AsyncPresenter::wanted_for(None, false, true, false, false, NVIDIA_VENDOR_ID));
        assert!(!AsyncPresenter::wanted_for(Some("0"), false, true, false, false, NVIDIA_VENDOR_ID));

        // Windows + AMD / Intel (both Arc dGPU and Arc/Xe iGPU): opt-in by default
        assert!(!AsyncPresenter::wanted_for(None, false, true, false, false, AMD_VENDOR_ID));
        assert!(!AsyncPresenter::wanted_for(None, false, true, false, false, 0x8086));

        // macOS (MoltenVK): default on unless explicitly disabled
        assert!(AsyncPresenter::wanted_for(None, false, false, true, false, 0x106B)); // Apple
        assert!(!AsyncPresenter::wanted_for(Some("0"), false, false, true, false, 0x106B));

        // Android (Adreno / Mali / Turnip): default on unless explicitly disabled
        assert!(AsyncPresenter::wanted_for(None, false, false, false, true, 0x5143)); // Qualcomm
        assert!(AsyncPresenter::wanted_for(None, false, false, false, true, 0x13B5)); // ARM Mali
        assert!(!AsyncPresenter::wanted_for(Some("0"), false, false, false, true, 0x5143));

        // Other platforms: opt-in by default
        assert!(!AsyncPresenter::wanted_for(None, false, false, false, false, NVIDIA_VENDOR_ID));

        // Explicit opt-in enables on any platform/vendor
        assert!(AsyncPresenter::wanted_for(Some("1"), false, true, false, false, AMD_VENDOR_ID));
        assert!(AsyncPresenter::wanted_for(Some("true"), true, false, false, false, AMD_VENDOR_ID));
    }

    #[test]
    fn drain_cancels_pending_acquire_and_times_out_if_wedged() {
        let shared = Arc::new(Shared { state: Mutex::new(State::default()), changed: Condvar::new() });
        shared.lock().pending = 1;

        // If the worker never finishes, drain() returns timed_out within the budget instead of hanging.
        let wedged = drain_shared(&shared, Duration::from_millis(25));
        assert!(wedged.timed_out);
        assert!(wedged.acquired.is_none());
        assert!(shared.lock().cancel_acquire);

        // When a worker honours cancel_acquire and clears pending, drain() succeeds cleanly.
        let shared2 = Arc::new(Shared { state: Mutex::new(State::default()), changed: Condvar::new() });
        shared2.lock().pending = 1;
        let worker_shared = shared2.clone();
        let handle = std::thread::spawn(move || {
            let mut state = worker_shared.lock();
            while !state.cancel_acquire {
                state = worker_shared.changed.wait(state).unwrap();
            }
            state.pending = 0;
            worker_shared.changed.notify_all();
        });
        let clean = drain_shared(&shared2, Duration::from_secs(1));
        handle.join().unwrap();
        assert!(!clean.timed_out);
        assert!(!shared2.lock().cancel_acquire);
    }

    #[test]
    fn shutdown_wait_times_out_when_thread_is_stuck_and_succeeds_when_exited() {
        let shared = Arc::new(Shared { state: Mutex::new(State::default()), changed: Condvar::new() });
        assert!(!wait_for_exit(&shared, Duration::from_millis(20)));

        let worker_shared = shared.clone();
        let handle = std::thread::spawn(move || {
            let _guard = ExitGuard(&worker_shared);
        });
        assert!(wait_for_exit(&shared, Duration::from_secs(1)));
        handle.join().unwrap();
    }
}

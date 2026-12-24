//! Keeps the display from sleeping while the window is focused and a gamepad
//! has been used recently.
//!
//! Keyboard and mouse input already reset the OS idle timer, whereas raw HID /
//! XInput / evdev gamepad reads do not. We acquire an OS display-sleep
//! inhibitor on focused gamepad activity and release it as soon as the window
//! loses focus or the controller has been idle for [`IDLE_RELEASE`].

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod desktop {
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    /// Release the display inhibitor after this much focused gamepad inactivity.
    pub(super) const IDLE_RELEASE: Duration = Duration::from_secs(10 * 60);

    pub(crate) struct ScreenAwake {
        tx: Option<mpsc::Sender<bool>>,
        worker: Option<thread::JoinHandle<()>>,
        held: bool,
        last_pad_input: Option<Instant>,
    }

    impl ScreenAwake {
        pub(crate) fn new(app_name: &'static str) -> Self {
            let (tx, rx) = mpsc::channel::<bool>();
            let worker = thread::Builder::new()
                .name("zakuro-screen-awake".into())
                .spawn(move || worker_loop(rx, app_name))
                .ok();
            let tx = worker.as_ref().map(|_| tx);
            Self {
                tx,
                worker,
                held: false,
                last_pad_input: None,
            }
        }

        /// Update inhibitor state for the current frame.
        ///
        /// Fast-paths without reading the system clock when unfocused or when
        /// no gamepad activity is active or pending timeout.
        pub(crate) fn update(&mut self, focused: bool, pad_input: bool) {
            if !focused {
                self.on_focus_lost();
                return;
            }
            if !pad_input && !self.held && self.last_pad_input.is_none() {
                return;
            }
            self.update_at(focused, pad_input, Instant::now());
        }

        /// Release any held inhibitor immediately when the window loses focus,
        /// without touching the clock or discarding a recent gamepad timestamp.
        pub(crate) fn on_focus_lost(&mut self) {
            self.set_held(false);
        }

        pub(super) fn update_at(&mut self, focused: bool, pad_input: bool, now: Instant) {
            if focused && pad_input {
                self.last_pad_input = Some(now);
            }
            let recent = match self.last_pad_input {
                Some(t) if now.saturating_duration_since(t) < IDLE_RELEASE => true,
                Some(_) => {
                    self.last_pad_input = None;
                    false
                }
                None => false,
            };
            self.set_held(focused && recent);
        }

        fn set_held(&mut self, want: bool) {
            if want == self.held {
                return;
            }
            self.held = want;
            if let Some(tx) = &self.tx {
                let _ = tx.send(want);
            }
        }
    }

    impl Drop for ScreenAwake {
        fn drop(&mut self) {
            // Closing the channel wakes the worker so it drops any held OS
            // inhibitor cleanly before the thread exits.
            self.tx.take();
            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
            }
        }
    }

    fn worker_loop(rx: mpsc::Receiver<bool>, app_name: &'static str) {
        let mut inhibit: Option<sys::Inhibit> = None;
        while let Ok(mut want) = rx.recv() {
            // Coalesce bursty focus/activity toggles so we never queue up
            // redundant blocking OS or D-Bus round-trips.
            while let Ok(next) = rx.try_recv() {
                want = next;
            }
            if want && inhibit.is_none() {
                match sys::Inhibit::acquire(app_name) {
                    Ok(guard) => {
                        log::debug!("screen_awake: acquired display sleep inhibitor");
                        inhibit = Some(guard);
                    }
                    Err(err) => {
                        log::warn!("screen_awake: failed to inhibit display sleep: {err}");
                    }
                }
            } else if !want && inhibit.is_some() {
                inhibit = None;
                log::debug!("screen_awake: released display sleep inhibitor");
            }
        }
        drop(inhibit);
    }

    #[cfg(windows)]
    mod sys {
        const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
        const ES_DISPLAY_REQUIRED: u32 = 0x0000_0002;
        const ES_CONTINUOUS: u32 = 0x8000_0000;

        #[link(name = "kernel32")]
        extern "system" {
            fn SetThreadExecutionState(es_flags: u32) -> u32;
        }

        pub(super) struct Inhibit;

        impl Inhibit {
            pub(super) fn acquire(_app_name: &'static str) -> Result<Self, String> {
                // SAFETY: `SetThreadExecutionState` affects only the calling
                // worker thread, which owns both `acquire` and `Drop`.
                let prev = unsafe {
                    SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED)
                };
                if prev == 0 {
                    Err("SetThreadExecutionState returned 0".into())
                } else {
                    Ok(Self)
                }
            }
        }

        impl Drop for Inhibit {
            fn drop(&mut self) {
                // SAFETY: Clears the continuous flags on the same worker thread.
                unsafe {
                    SetThreadExecutionState(ES_CONTINUOUS);
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    mod sys {
        // `NSActivityIdleDisplaySleepDisabled` (implies `NSActivityIdleSystemSleepDisabled`).
        const NS_ACTIVITY_IDLE_DISPLAY_SLEEP_DISABLED: u64 = 1 << 40;

        pub(super) struct Inhibit {
            _guard: crate::macos_objc::ActivityGuard,
        }

        impl Inhibit {
            pub(super) fn acquire(_app_name: &'static str) -> Result<Self, String> {
                let guard = crate::macos_objc::ActivityGuard::acquire(
                    NS_ACTIVITY_IDLE_DISPLAY_SLEEP_DISABLED,
                    c"Active gamepad input",
                )
                .ok_or_else(|| "NSProcessInfo beginActivityWithOptions:reason: returned nil".to_owned())?;
                Ok(Self { _guard: guard })
            }
        }
    }

    #[cfg(target_os = "linux")]
    mod sys {
        use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
        use std::sync::OnceLock;

        const DBUS_BUS_SESSION: c_int = 0;
        const DBUS_TYPE_INVALID: c_int = 0;
        const DBUS_TYPE_STRING: c_int = b's' as c_int;
        const DBUS_TYPE_UINT32: c_int = b'u' as c_int;
        const DBUS_TIMEOUT_MS: c_int = 5_000;

        #[repr(C)]
        struct DBusError {
            name: *const c_char,
            message: *const c_char,
            dummy: c_uint,
            padding1: *mut c_void,
        }

        impl DBusError {
            fn zeroed() -> Self {
                Self {
                    name: std::ptr::null(),
                    message: std::ptr::null(),
                    dummy: 0,
                    padding1: std::ptr::null_mut(),
                }
            }
        }

        #[derive(Clone, Copy)]
        struct Api {
            error_init: unsafe extern "C" fn(*mut DBusError),
            error_free: unsafe extern "C" fn(*mut DBusError),
            error_is_set: unsafe extern "C" fn(*const DBusError) -> c_uint,
            bus_get_private: unsafe extern "C" fn(c_int, *mut DBusError) -> *mut c_void,
            connection_set_exit_on_disconnect: unsafe extern "C" fn(*mut c_void, c_uint),
            connection_close: unsafe extern "C" fn(*mut c_void),
            connection_unref: unsafe extern "C" fn(*mut c_void),
            connection_send_with_reply_and_block:
                unsafe extern "C" fn(*mut c_void, *mut c_void, c_int, *mut DBusError) -> *mut c_void,
            message_new_method_call: unsafe extern "C" fn(
                *const c_char,
                *const c_char,
                *const c_char,
                *const c_char,
            ) -> *mut c_void,
            message_append_args: unsafe extern "C" fn(*mut c_void, c_int, ...) -> c_uint,
            message_get_args: unsafe extern "C" fn(*mut c_void, *mut DBusError, c_int, ...) -> c_uint,
            message_unref: unsafe extern "C" fn(*mut c_void),
        }

        struct Target {
            bus: &'static CStr,
            path: &'static CStr,
            iface: &'static CStr,
        }

        const TARGETS: &[Target] = &[
            Target {
                bus: c"org.freedesktop.ScreenSaver",
                path: c"/org/freedesktop/ScreenSaver",
                iface: c"org.freedesktop.ScreenSaver",
            },
            Target {
                bus: c"org.freedesktop.ScreenSaver",
                path: c"/ScreenSaver",
                iface: c"org.freedesktop.ScreenSaver",
            },
            Target {
                bus: c"org.freedesktop.PowerManagement.Inhibit",
                path: c"/org/freedesktop/PowerManagement/Inhibit",
                iface: c"org.freedesktop.PowerManagement.Inhibit",
            },
        ];

        static API: OnceLock<Result<Api, String>> = OnceLock::new();

        fn load_api() -> Result<Api, String> {
            API.get_or_init(|| {
                // SAFETY: Dynamically loads `libdbus-1.so.3` once for the lifetime
                // of the process; the handle is intentionally never unloaded.
                unsafe {
                    let lib = libc::dlopen(c"libdbus-1.so.3".as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
                    if lib.is_null() {
                        return Err("could not load libdbus-1.so.3".into());
                    }
                    macro_rules! sym {
                        ($name:literal) => {{
                            let ptr = libc::dlsym(lib, $name.as_ptr());
                            if ptr.is_null() {
                                return Err(format!("missing symbol {:?}", $name));
                            }
                            std::mem::transmute(ptr)
                        }};
                    }
                    Ok(Api {
                        error_init: sym!(c"dbus_error_init"),
                        error_free: sym!(c"dbus_error_free"),
                        error_is_set: sym!(c"dbus_error_is_set"),
                        bus_get_private: sym!(c"dbus_bus_get_private"),
                        connection_set_exit_on_disconnect: sym!(c"dbus_connection_set_exit_on_disconnect"),
                        connection_close: sym!(c"dbus_connection_close"),
                        connection_unref: sym!(c"dbus_connection_unref"),
                        connection_send_with_reply_and_block: sym!(
                            c"dbus_connection_send_with_reply_and_block"
                        ),
                        message_new_method_call: sym!(c"dbus_message_new_method_call"),
                        message_append_args: sym!(c"dbus_message_append_args"),
                        message_get_args: sym!(c"dbus_message_get_args"),
                        message_unref: sym!(c"dbus_message_unref"),
                    })
                }
            })
            .clone()
        }

        unsafe fn format_dbus_error(err: &DBusError) -> String {
            let name = if err.name.is_null() {
                "dbus error"
            } else {
                CStr::from_ptr(err.name).to_str().unwrap_or("dbus error")
            };
            let msg = if err.message.is_null() {
                ""
            } else {
                CStr::from_ptr(err.message).to_str().unwrap_or("")
            };
            if msg.is_empty() {
                name.to_owned()
            } else {
                format!("{name}: {msg}")
            }
        }

        pub(super) struct Inhibit {
            api: Api,
            conn: *mut c_void,
            target: &'static Target,
            cookie: u32,
        }

        impl Inhibit {
            pub(super) fn acquire(app_name: &'static str) -> Result<Self, String> {
                let api = load_api()?;
                let app_cstr = CString::new(app_name).unwrap_or_else(|_| c"Zakuro".to_owned());

                // SAFETY: All libdbus pointers are validated before use and
                // freed along every error and drop path.
                unsafe {
                    let mut err = DBusError::zeroed();
                    (api.error_init)(&mut err);
                    let conn = (api.bus_get_private)(DBUS_BUS_SESSION, &mut err);
                    if conn.is_null() {
                        let msg = format_dbus_error(&err);
                        (api.error_free)(&mut err);
                        return Err(format!("session bus unavailable: {msg}"));
                    }
                    (api.error_free)(&mut err);
                    // Prevent libdbus from calling `_exit(1)` if the session bus
                    // restarts or drops across suspend/resume.
                    (api.connection_set_exit_on_disconnect)(conn, 0);

                    let mut last_err = String::from("no screensaver D-Bus service responded");
                    for target in TARGETS {
                        match try_inhibit(api, conn, target, &app_cstr) {
                            Ok(cookie) => {
                                return Ok(Self {
                                    api,
                                    conn,
                                    target,
                                    cookie,
                                });
                            }
                            Err(e) => last_err = e,
                        }
                    }

                    (api.connection_close)(conn);
                    (api.connection_unref)(conn);
                    Err(last_err)
                }
            }
        }

        unsafe fn try_inhibit(
            api: Api,
            conn: *mut c_void,
            target: &Target,
            app_name: &CStr,
        ) -> Result<u32, String> {
            let msg = (api.message_new_method_call)(
                target.bus.as_ptr(),
                target.path.as_ptr(),
                target.iface.as_ptr(),
                c"Inhibit".as_ptr(),
            );
            if msg.is_null() {
                return Err("dbus_message_new_method_call returned null".into());
            }

            let app_ptr = app_name.as_ptr();
            let reason_ptr = c"Active gamepad input".as_ptr();
            let appended = (api.message_append_args)(
                msg,
                DBUS_TYPE_STRING,
                &app_ptr as *const *const c_char,
                DBUS_TYPE_STRING,
                &reason_ptr as *const *const c_char,
                DBUS_TYPE_INVALID,
            );
            if appended == 0 {
                (api.message_unref)(msg);
                return Err("dbus_message_append_args failed".into());
            }

            let mut err = DBusError::zeroed();
            (api.error_init)(&mut err);
            let reply = (api.connection_send_with_reply_and_block)(conn, msg, DBUS_TIMEOUT_MS, &mut err);
            (api.message_unref)(msg);
            if reply.is_null() {
                let text = format_dbus_error(&err);
                (api.error_free)(&mut err);
                return Err(text);
            }

            let mut cookie: u32 = 0;
            let ok = (api.message_get_args)(
                reply,
                &mut err,
                DBUS_TYPE_UINT32,
                &mut cookie as *mut u32,
                DBUS_TYPE_INVALID,
            );
            (api.message_unref)(reply);
            if ok == 0 || (api.error_is_set)(&err) != 0 {
                let text = format_dbus_error(&err);
                (api.error_free)(&mut err);
                return Err(text);
            }
            (api.error_free)(&mut err);
            Ok(cookie)
        }

        impl Drop for Inhibit {
            fn drop(&mut self) {
                // SAFETY: `self.conn` is a live private D-Bus connection owned
                // exclusively by this `Inhibit` instance on the worker thread.
                unsafe {
                    let msg = (self.api.message_new_method_call)(
                        self.target.bus.as_ptr(),
                        self.target.path.as_ptr(),
                        self.target.iface.as_ptr(),
                        c"UnInhibit".as_ptr(),
                    );
                    if !msg.is_null() {
                        let appended = (self.api.message_append_args)(
                            msg,
                            DBUS_TYPE_UINT32,
                            &self.cookie as *const u32,
                            DBUS_TYPE_INVALID,
                        );
                        if appended != 0 {
                            let mut err = DBusError::zeroed();
                            (self.api.error_init)(&mut err);
                            let reply = (self.api.connection_send_with_reply_and_block)(
                                self.conn,
                                msg,
                                DBUS_TIMEOUT_MS,
                                &mut err,
                            );
                            if !reply.is_null() {
                                (self.api.message_unref)(reply);
                            }
                            (self.api.error_free)(&mut err);
                        }
                        (self.api.message_unref)(msg);
                    }
                    (self.api.connection_close)(self.conn);
                    (self.api.connection_unref)(self.conn);
                }
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn harness() -> (ScreenAwake, mpsc::Receiver<bool>) {
            let (tx, rx) = mpsc::channel();
            let state = ScreenAwake {
                tx: Some(tx),
                worker: None,
                held: false,
                last_pad_input: None,
            };
            (state, rx)
        }

        #[test]
        fn acquires_on_focused_pad_input_and_releases_after_idle_timeout() {
            let (mut sa, rx) = harness();
            let t0 = Instant::now();

            // Pure keyboard/mouse use never acquires.
            sa.update_at(true, false, t0);
            assert!(!sa.held);
            assert!(rx.try_recv().is_err());

            // Gamepad input while focused acquires once.
            sa.update_at(true, true, t0);
            assert!(sa.held);
            assert_eq!(rx.try_recv().ok(), Some(true));

            // Subsequent frames before the timeout do not re-send.
            sa.update_at(true, false, t0 + IDLE_RELEASE - Duration::from_secs(1));
            assert!(sa.held);
            assert!(rx.try_recv().is_err());

            // At the idle timeout, release and clear `last_pad_input`.
            sa.update_at(true, false, t0 + IDLE_RELEASE);
            assert!(!sa.held);
            assert!(sa.last_pad_input.is_none());
            assert_eq!(rx.try_recv().ok(), Some(false));
        }

        #[test]
        fn focus_loss_releases_immediately_and_refocus_within_window_reacquires() {
            let (mut sa, rx) = harness();
            let t0 = Instant::now();

            sa.update_at(true, true, t0);
            assert_eq!(rx.try_recv().ok(), Some(true));

            // Unfocus releases right away without dropping `last_pad_input`.
            sa.on_focus_lost();
            assert!(!sa.held);
            assert!(sa.last_pad_input.is_some());
            assert_eq!(rx.try_recv().ok(), Some(false));

            // Refocusing within IDLE_RELEASE re-acquires without needing a new button press.
            sa.update_at(true, false, t0 + Duration::from_secs(30));
            assert!(sa.held);
            assert_eq!(rx.try_recv().ok(), Some(true));

            // Unfocusing and returning after IDLE_RELEASE does not re-acquire.
            sa.on_focus_lost();
            assert_eq!(rx.try_recv().ok(), Some(false));
            sa.update_at(true, false, t0 + IDLE_RELEASE + Duration::from_secs(1));
            assert!(!sa.held);
            assert!(sa.last_pad_input.is_none());
            assert!(rx.try_recv().is_err());
        }

        #[test]
        fn unfocused_pad_input_is_ignored() {
            let (mut sa, rx) = harness();
            let t0 = Instant::now();

            sa.update_at(false, true, t0);
            assert!(!sa.held);
            assert!(sa.last_pad_input.is_none());
            assert!(rx.try_recv().is_err());
        }
    }
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub(crate) use desktop::ScreenAwake;

/// Zero-cost no-op stub on Android and Switch where the OS/console manages
/// display sleep directly and we should not spawn an unused worker thread.
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub(crate) struct ScreenAwake;

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
impl ScreenAwake {
    #[inline]
    pub(crate) fn new(_app_name: &'static str) -> Self {
        Self
    }

    #[inline]
    pub(crate) fn update(&mut self, _focused: bool, _pad_input: bool) {}

    #[inline]
    pub(crate) fn on_focus_lost(&mut self) {}
}

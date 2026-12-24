//! Android JNI bridge, virtual/external controller state, device gyro integration,
//! SAF document picker coordination, and share/clipboard helpers.
//!
//! Only the JNI entrypoints and `JavaVM` calls are `cfg(target_os = "android")`; the
//! pure-Rust state/input/gyro mapping logic compiles everywhere so it can be unit-tested
//! directly on the host with `cargo test`.

use std::collections::HashMap;
use std::path::PathBuf;
#[cfg(not(target_os = "android"))]
#[allow(unused_imports)]
use std::path::Path;
use std::sync::Mutex;

use gilrs::Button;

use crate::gyro::{BiasFilter, GyroDelta, HidButtons, HidGamepadState};

pub const PICK_ROM: i32 = 1;
pub const PICK_MOD_ZIP: i32 = 2;
pub const PICK_TEXTURE_ZIP: i32 = 3;
pub const PICK_IMAGE: i32 = 4;
pub const PICK_BACKGROUND: i32 = 5;
pub const PICK_SAVE_FILES: i32 = 6;
pub const PICK_MOD_FOLDER: i32 = 7;
pub const PICK_VOICE_PACK: i32 = 8;
pub const PICK_FONT: i32 = 9;
pub const PICK_SETTINGS_PRESET: i32 = 10;

const TRIGGER_AXIS_THRESHOLD: f32 = 0.40;
const AXIS_WAKE_THRESHOLD: f32 = 0.15;
const ANDROID_ROLL_BLEND: f32 = 0.35;

/// Android `KeyEvent` keycodes needed for physical controller & IME mapping.
pub mod keycode {
    pub const BACK: i32 = 4;
    pub const DPAD_UP: i32 = 19;
    pub const DPAD_DOWN: i32 = 20;
    pub const DPAD_LEFT: i32 = 21;
    pub const DPAD_RIGHT: i32 = 22;
    pub const DPAD_CENTER: i32 = 23;
    pub const ENTER: i32 = 66;
    pub const DEL: i32 = 67;
    pub const BUTTON_A: i32 = 96;
    pub const BUTTON_B: i32 = 97;
    pub const BUTTON_X: i32 = 99;
    pub const BUTTON_Y: i32 = 100;
    pub const BUTTON_L1: i32 = 102;
    pub const BUTTON_R1: i32 = 103;
    pub const BUTTON_L2: i32 = 104;
    pub const BUTTON_R2: i32 = 105;
    pub const BUTTON_THUMBL: i32 = 106;
    pub const BUTTON_THUMBR: i32 = 107;
    pub const BUTTON_START: i32 = 108;
    pub const BUTTON_SELECT: i32 = 109;
    pub const BUTTON_MODE: i32 = 110;
    pub const ESCAPE: i32 = 111;
    pub const NUMPAD_ENTER: i32 = 160;
}

#[derive(Debug)]
struct AndroidGamepadState {
    connected: bool,
    device_name: String,
    digital_buttons: HidButtons,
    hat_buttons: HidButtons,
    analog_trigger_buttons: HidButtons,
    left_stick: (f32, f32),
    right_stick: (f32, f32),
}

impl AndroidGamepadState {
    const fn new() -> Self {
        Self {
            connected: false,
            device_name: String::new(),
            digital_buttons: HidButtons(0),
            hat_buttons: HidButtons(0),
            analog_trigger_buttons: HidButtons(0),
            left_stick: (0.0, 0.0),
            right_stick: (0.0, 0.0),
        }
    }

    fn effective_buttons(&self) -> HidButtons {
        HidButtons(self.digital_buttons.0 | self.hat_buttons.0 | self.analog_trigger_buttons.0)
    }

    fn snapshot(&self) -> Option<HidGamepadState> {
        if !self.connected {
            return None;
        }
        Some(HidGamepadState {
            vid: 0,
            pid: 0,
            companion_pid: None,
            name: if self.device_name.is_empty() {
                "Android Controller".to_owned()
            } else {
                self.device_name.clone()
            },
            buttons: self.effective_buttons(),
            left_stick: self.left_stick,
            right_stick: self.right_stick,
        })
    }
}

struct AndroidGyroState {
    filter: BiasFilter,
    yaw_turns: f32,
    pitch_turns: f32,
}

impl AndroidGyroState {
    const fn new() -> Self {
        Self {
            filter: BiasFilter::new(),
            yaw_turns: 0.0,
            pitch_turns: 0.0,
        }
    }
}

/// Ordered Android IME event (text delta or special keycode) so swipe-typing /
/// autocorrect (`DEL` followed by replacement `Text`) replays in exact order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AndroidImeEvent {
    Text(String),
    SpecialKey(i32),
}

struct BridgeState {
    data_dir: Option<PathBuf>,
    native_lib_dir: Option<PathBuf>,
    driver_tmp_dir: Option<PathBuf>,
    safe_insets: [f32; 4],
    secondary_display_info: Option<(u32, u32)>,
    secondary_touch: Option<(u16, u16)>,
    launch_rom: Option<PathBuf>,
    rl_session: Option<String>,
    ime_events: Vec<AndroidImeEvent>,
    ime_dismissed: bool,
    back_pressed: bool,
    picked_files: HashMap<i32, Option<PathBuf>>,
    custom_driver_result: Option<(Option<PathBuf>, Option<String>)>,
    gamepad: AndroidGamepadState,
    gyro: AndroidGyroState,
}

impl BridgeState {
    fn new() -> Self {
        Self {
            data_dir: None,
            native_lib_dir: None,
            driver_tmp_dir: None,
            safe_insets: [0.0; 4],
            secondary_display_info: None,
            secondary_touch: None,
            launch_rom: None,
            rl_session: None,
            ime_events: Vec::new(),
            ime_dismissed: false,
            back_pressed: false,
            picked_files: HashMap::new(),
            custom_driver_result: None,
            gamepad: AndroidGamepadState::new(),
            gyro: AndroidGyroState::new(),
        }
    }
}

static BRIDGE: Mutex<Option<BridgeState>> = Mutex::new(None);

fn with_state<R>(f: impl FnOnce(&mut BridgeState) -> R) -> R {
    let mut guard = BRIDGE.lock().unwrap_or_else(|e| e.into_inner());
    let state = guard.get_or_insert_with(BridgeState::new);
    f(state)
}

/// Maps an Android `KeyEvent` button/dpad keycode into a normalized `gilrs::Button`.
pub fn map_android_button(keycode: i32) -> Option<Button> {
    match keycode {
        keycode::BUTTON_A | keycode::DPAD_CENTER => Some(Button::South),
        keycode::BUTTON_B => Some(Button::East),
        keycode::BUTTON_X => Some(Button::West),
        keycode::BUTTON_Y => Some(Button::North),
        keycode::BUTTON_L1 => Some(Button::LeftTrigger),
        keycode::BUTTON_R1 => Some(Button::RightTrigger),
        keycode::BUTTON_L2 => Some(Button::LeftTrigger2),
        keycode::BUTTON_R2 => Some(Button::RightTrigger2),
        keycode::BUTTON_THUMBL => Some(Button::LeftThumb),
        keycode::BUTTON_THUMBR => Some(Button::RightThumb),
        keycode::BUTTON_START => Some(Button::Start),
        keycode::BUTTON_SELECT => Some(Button::Select),
        keycode::BUTTON_MODE => Some(Button::Mode),
        keycode::DPAD_UP => Some(Button::DPadUp),
        keycode::DPAD_DOWN => Some(Button::DPadDown),
        keycode::DPAD_LEFT => Some(Button::DPadLeft),
        keycode::DPAD_RIGHT => Some(Button::DPadRight),
        _ => None,
    }
}

pub fn set_data_dir(path: PathBuf) {
    with_state(|s| s.data_dir = Some(path));
}

pub fn data_dir() -> Option<PathBuf> {
    with_state(|s| s.data_dir.clone())
}

pub fn set_driver_dirs(native_lib_dir: Option<PathBuf>, driver_tmp_dir: Option<PathBuf>) {
    with_state(|s| {
        if native_lib_dir.is_some() {
            s.native_lib_dir = native_lib_dir.clone();
        }
        if driver_tmp_dir.is_some() {
            s.driver_tmp_dir = driver_tmp_dir.clone();
        }
        zakuro_gpu::set_android_driver_dirs(s.native_lib_dir.clone(), s.driver_tmp_dir.clone());
    });
}

pub fn driver_dirs() -> (Option<PathBuf>, Option<PathBuf>) {
    with_state(|s| (s.native_lib_dir.clone(), s.driver_tmp_dir.clone()))
}

fn sanitize_inset(value: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

/// Records Android display cutout safe-area insets in logical dp `[left, top, right, bottom]`.
pub fn set_safe_insets(left: f32, top: f32, right: f32, bottom: f32) {
    with_state(|s| {
        s.safe_insets = [
            sanitize_inset(left),
            sanitize_inset(top),
            sanitize_inset(right),
            sanitize_inset(bottom),
        ];
    });
}

/// Returns Android display cutout safe-area insets in logical dp `[left, top, right, bottom]`.
pub fn safe_insets() -> [f32; 4] {
    with_state(|s| s.safe_insets)
}

/// Records whether a secondary physical Android display (dual-screen handheld or
/// external monitor) is currently attached, along with its pixel dimensions.
pub fn set_secondary_display_info(connected: bool, width: u32, height: u32) {
    with_state(|s| {
        s.secondary_display_info = (connected && width > 0 && height > 0).then_some((width, height));
        if !connected {
            s.secondary_touch = None;
        }
    });
}

/// Returns `(width, height)` in pixels of the connected secondary Android display, if any.
pub fn secondary_display_info() -> Option<(u32, u32)> {
    with_state(|s| s.secondary_display_info)
}

/// Records direct touch input on the secondary physical display (`norm_x`, `norm_y` in `0.0..=1.0`),
/// mapped to the Nintendo 3DS bottom touchscreen (`0..=319`, `0..=239`).
pub fn on_secondary_touch(down: bool, norm_x: f32, norm_y: f32) {
    with_state(|s| {
        if !down || !norm_x.is_finite() || !norm_y.is_finite() {
            s.secondary_touch = None;
        } else {
            let x = (norm_x.clamp(0.0, 1.0) * 319.0).round() as u16;
            let y = (norm_y.clamp(0.0, 1.0) * 239.0).round() as u16;
            s.secondary_touch = Some((x.min(319), y.min(239)));
        }
    });
}

/// Returns the current 3DS bottom-screen touch coordinate from the secondary physical display, if active.
pub fn secondary_touch() -> Option<(u16, u16)> {
    with_state(|s| s.secondary_touch)
}

/// Queues a ROM path delivered by a handheld frontend / `ACTION_VIEW` launch intent.
pub fn set_launch_rom(path: PathBuf) {
    with_state(|s| s.launch_rom = Some(path));
}

/// Takes any pending ROM path delivered by an Android launch intent.
pub fn take_launch_rom() -> Option<PathBuf> {
    with_state(|s| s.launch_rom.take())
}

/// Records the `RL_SESSION` extra delivered by RecompLauncher Android (`tcp:<port>:<key>`).
pub fn set_rl_session(session: Option<String>) {
    let cleaned = session
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    with_state(|s| s.rl_session = cleaned);
}

/// Returns the `RL_SESSION` value received via Android launch intent, if any.
pub fn rl_session() -> Option<String> {
    with_state(|s| s.rl_session.clone())
}

/// Queues UTF-8 text delivered by Android's soft keyboard (IME) or hardware keyboard.
pub fn on_text_input(text: String) {
    if text.is_empty() {
        return;
    }
    with_state(|s| s.ime_events.push(AndroidImeEvent::Text(text)));
}

/// Queues a special non-gamepad Android keycode (`DEL`, `ENTER`, `NUMPAD_ENTER`, `ESCAPE`).
pub fn on_special_key(code: i32) {
    with_state(|s| s.ime_events.push(AndroidImeEvent::SpecialKey(code)));
}

/// Drains all queued Android IME text chunks and special keycodes in exact FIFO order.
pub fn take_ime_events() -> Vec<AndroidImeEvent> {
    with_state(|s| std::mem::take(&mut s.ime_events))
}

/// Records that the Android soft keyboard was dismissed by the user or `onPause()`.
pub fn on_ime_dismissed() {
    with_state(|s| s.ime_dismissed = true);
}

/// Returns and clears the pending Android IME-dismissed notification.
pub fn take_ime_dismissed() -> bool {
    with_state(|s| std::mem::take(&mut s.ime_dismissed))
}

pub fn poll_back_pressed() -> bool {
    with_state(|s| std::mem::take(&mut s.back_pressed))
}

pub fn set_gamepad_connection(connected: bool, name: Option<&str>) {
    with_state(|s| {
        s.gamepad.connected = connected;
        if let Some(name) = name.filter(|n| !n.trim().is_empty()) {
            s.gamepad.device_name = name.to_owned();
        }
        if !connected {
            s.gamepad.digital_buttons = HidButtons(0);
            s.gamepad.hat_buttons = HidButtons(0);
            s.gamepad.analog_trigger_buttons = HidButtons(0);
            s.gamepad.left_stick = (0.0, 0.0);
            s.gamepad.right_stick = (0.0, 0.0);
        }
    });
}

pub fn on_gamepad_button(code: i32, down: bool) {
    with_state(|s| {
        if code == keycode::BACK {
            if down {
                s.back_pressed = true;
            }
            return;
        }
        if let Some(btn) = map_android_button(code) {
            s.gamepad.connected = true;
            s.gamepad.digital_buttons.set(btn, down);
        }
    });
}

/// Applies Android `MotionEvent` controller axes:
/// `ly` and `ry` follow Android's `+1.0 = down` / `-1.0 = up` convention and are inverted
/// to `HidGamepadState`'s `+y = up` convention. `hat_y` also uses `+1.0 = down`.
pub fn on_gamepad_axes(lx: f32, ly: f32, rx: f32, ry: f32, l2: f32, r2: f32, hat_x: f32, hat_y: f32) {
    with_state(|s| {
        let moving = lx.abs() > AXIS_WAKE_THRESHOLD
            || ly.abs() > AXIS_WAKE_THRESHOLD
            || rx.abs() > AXIS_WAKE_THRESHOLD
            || ry.abs() > AXIS_WAKE_THRESHOLD
            || l2 > AXIS_WAKE_THRESHOLD
            || r2 > AXIS_WAKE_THRESHOLD
            || hat_x.abs() > 0.5
            || hat_y.abs() > 0.5;
        if moving {
            s.gamepad.connected = true;
        }
        if !s.gamepad.connected {
            return;
        }
        s.gamepad.left_stick = (lx.clamp(-1.0, 1.0), (-ly).clamp(-1.0, 1.0));
        s.gamepad.right_stick = (rx.clamp(-1.0, 1.0), (-ry).clamp(-1.0, 1.0));

        let mut hat = HidButtons::default();
        hat.set(Button::DPadLeft, hat_x <= -0.5);
        hat.set(Button::DPadRight, hat_x >= 0.5);
        hat.set(Button::DPadUp, hat_y <= -0.5);
        hat.set(Button::DPadDown, hat_y >= 0.5);
        s.gamepad.hat_buttons = hat;

        let mut trig = HidButtons::default();
        trig.set(Button::LeftTrigger2, l2 >= TRIGGER_AXIS_THRESHOLD);
        trig.set(Button::RightTrigger2, r2 >= TRIGGER_AXIS_THRESHOLD);
        s.gamepad.analog_trigger_buttons = trig;
    });
}

pub fn gamepad_state() -> Option<HidGamepadState> {
    with_state(|s| s.gamepad.snapshot())
}

/// Integrates a display-aligned Android gyro sample (`rad/s`) into accumulated turns:
/// - `gx`: pitch up (`rad/s`, `+` aims reticle up)
/// - `gy`: yaw right (`rad/s`, `+` aims reticle right)
/// - `gz`: roll clockwise (`rad/s`, blended slightly into yaw)
/// - `dt_sec`: sample interval in seconds
pub fn on_gyro_sample(gx: f32, gy: f32, gz: f32, dt_sec: f32) {
    if !gx.is_finite() || !gy.is_finite() || !gz.is_finite() || !dt_sec.is_finite() || dt_sec <= 0.0 {
        return;
    }
    let dt = dt_sec.clamp(0.0005, 0.05);
    let raw_yaw_dps = (gy + ANDROID_ROLL_BLEND * gz).to_degrees();
    let raw_pitch_dps = gx.to_degrees();
    with_state(|s| {
        let (yaw_tps, pitch_tps) = s.gyro.filter.filter_turns_per_sec(raw_yaw_dps, raw_pitch_dps, dt);
        s.gyro.yaw_turns += yaw_tps * dt;
        s.gyro.pitch_turns += pitch_tps * dt;
    });
}

pub fn take_gyro_delta() -> GyroDelta {
    with_state(|s| {
        let delta = GyroDelta {
            yaw_right_turns: s.gyro.yaw_turns,
            pitch_up_turns: s.gyro.pitch_turns,
        };
        s.gyro.yaw_turns = 0.0;
        s.gyro.pitch_turns = 0.0;
        delta
    })
}

pub fn recalibrate_gyro() {
    with_state(|s| {
        s.gyro.filter.reset();
        s.gyro.yaw_turns = 0.0;
        s.gyro.pitch_turns = 0.0;
    });
}

pub fn record_picked_file(request_id: i32, path: Option<PathBuf>) {
    with_state(|s| {
        s.picked_files.insert(request_id, path);
    });
}

pub fn take_picked_file(request_id: i32) -> Option<Option<PathBuf>> {
    with_state(|s| s.picked_files.remove(&request_id))
}

pub fn record_custom_driver_result(path: Option<PathBuf>, name: Option<String>) {
    with_state(|s| {
        s.custom_driver_result = Some((path, name));
    });
}

pub fn take_custom_driver_result() -> Option<(Option<PathBuf>, Option<String>)> {
    with_state(|s| s.custom_driver_result.take())
}

#[cfg(target_os = "android")]
mod imp {
    use std::ffi::{CStr, CString};
    use std::os::raw::{c_char, c_int};
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, OnceLock};

    use jni::objects::{GlobalRef, JObject, JString, JValue};
    use jni::sys::{jboolean, jfloat, jint, JNI_TRUE};
    use jni::{JNIEnv, JavaVM};

    use super::{
        on_gamepad_axes, on_gamepad_button, on_gyro_sample, on_ime_dismissed, on_secondary_touch,
        on_special_key, on_text_input, record_custom_driver_result, record_picked_file,
        set_data_dir, set_driver_dirs, set_gamepad_connection, set_launch_rom, set_rl_session,
        set_safe_insets, set_secondary_display_info,
    };

    struct JvmHandle {
        vm: JavaVM,
        activity: Mutex<Option<GlobalRef>>,
    }

    // `JavaVM` is thread-safe (`Send + Sync`); `GlobalRef` is thread-safe across JNI attachments.
    unsafe impl Send for JvmHandle {}
    unsafe impl Sync for JvmHandle {}

    static JVM: OnceLock<JvmHandle> = OnceLock::new();
    static SECONDARY_FRAME_BUF: Mutex<Option<(GlobalRef, usize)>> = Mutex::new(None);

    unsafe extern "C" {
        fn __system_property_get(name: *const c_char, value: *mut c_char) -> c_int;
    }

    pub fn system_property(name: &str) -> Option<String> {
        let cname = CString::new(name).ok()?;
        let mut buf = [0u8; 92];
        // SAFETY: `cname` is nul-terminated and `buf` is at least `PROP_VALUE_MAX` (92) bytes.
        let len = unsafe { __system_property_get(cname.as_ptr(), buf.as_mut_ptr().cast()) };
        if len <= 0 {
            return None;
        }
        let len = (len as usize).min(buf.len() - 1);
        let cstr = CStr::from_bytes_until_nul(&buf[..=len]).ok()?;
        cstr.to_str().ok().map(ToOwned::to_owned)
    }

    fn register_activity(env: &mut JNIEnv<'_>, thiz: &JObject<'_>) {
        if let Ok(vm) = env.get_java_vm() {
            let handle = JVM.get_or_init(|| JvmHandle {
                vm,
                activity: Mutex::new(None),
            });
            if !thiz.is_null() {
                if let Ok(global) = env.new_global_ref(thiz) {
                    if let Ok(mut guard) = handle.activity.lock() {
                        *guard = Some(global);
                    }
                }
            }
        }
    }

    fn with_activity<F>(f: F) -> bool
    where
        F: FnOnce(&mut JNIEnv<'_>, &JObject<'_>) -> Result<(), jni::errors::Error>,
    {
        let Some(handle) = JVM.get() else {
            return false;
        };
        let Ok(mut env) = handle.vm.attach_current_thread() else {
            return false;
        };
        let activity = match handle.activity.lock() {
            Ok(guard) => match guard.as_ref() {
                Some(r) => r.clone(),
                None => return false,
            },
            Err(_) => return false,
        };
        let res = env.with_local_frame(16, |env| f(env, activity.as_obj()));
        // Drop the GlobalRef while this thread is still attached to the JVM.
        drop(activity);
        res.is_ok()
    }

    fn jstring_opt(env: &mut JNIEnv<'_>, s: &JString<'_>) -> Option<String> {
        if s.is_null() {
            return None;
        }
        env.get_string(s).ok().and_then(|js| {
            let val: String = js.into();
            if val.is_empty() { None } else { Some(val) }
        })
    }

    pub fn open_saf_document(request_id: i32, mime_filter: &str, subdir_hint: &str) -> bool {
        with_activity(|env, act| {
            let mime = env.new_string(mime_filter)?;
            let hint = env.new_string(subdir_hint)?;
            env.call_method(
                act,
                "openSafDocument",
                "(ILjava/lang/String;Ljava/lang/String;)V",
                &[
                    JValue::Int(request_id as jint),
                    JValue::Object(&mime),
                    JValue::Object(&hint),
                ],
            )?;
            Ok(())
        })
    }

    pub fn open_custom_driver_picker() -> bool {
        with_activity(|env, act| {
            env.call_method(act, "pickCustomDriver", "()V", &[])?;
            Ok(())
        })
    }

    pub fn share_log_file(path: &Path) -> bool {
        with_activity(|env, act| {
            let p = env.new_string(path.to_string_lossy().as_ref())?;
            env.call_method(act, "shareLogFile", "(Ljava/lang/String;)V", &[JValue::Object(&p)])?;
            Ok(())
        })
    }

    pub fn export_file_to_user(path: &Path, suggested_name: &str, mime_type: &str) -> bool {
        with_activity(|env, act| {
            let p = env.new_string(path.to_string_lossy().as_ref())?;
            let name = env.new_string(suggested_name)?;
            let mime = env.new_string(mime_type)?;
            env.call_method(
                act,
                "exportFileToUser",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
                &[JValue::Object(&p), JValue::Object(&name), JValue::Object(&mime)],
            )?;
            Ok(())
        })
    }

    pub fn copy_to_clipboard(text: &str) -> bool {
        with_activity(|env, act| {
            let jtext = env.new_string(text)?;
            env.call_method(act, "copyToClipboard", "(Ljava/lang/String;)V", &[JValue::Object(&jtext)])?;
            Ok(())
        })
    }

    pub fn set_gyro_enabled(enabled: bool) {
        let _ = with_activity(|env, act| {
            env.call_method(
                act,
                "setGyroEnabled",
                "(Z)V",
                &[JValue::Bool(if enabled { 1 } else { 0 })],
            )?;
            Ok(())
        });
    }

    pub fn set_soft_keyboard_visible(show: bool) {
        let _ = with_activity(|env, act| {
            env.call_method(
                act,
                "showSoftKeyboard",
                "(Z)V",
                &[JValue::Bool(if show { 1 } else { 0 })],
            )?;
            Ok(())
        });
    }

    pub fn vibrate_ms(ms: u32) {
        if ms == 0 {
            return;
        }
        let clamped = ms.min(i32::MAX as u32) as jint;
        let _ = with_activity(|env, act| {
            env.call_method(act, "vibrateMs", "(I)V", &[JValue::Int(clamped)])?;
            Ok(())
        });
    }

    pub fn set_orientation_mode(mode: i32) {
        let _ = with_activity(|env, act| {
            env.call_method(act, "setOrientationMode", "(I)V", &[JValue::Int(mode as jint)])?;
            Ok(())
        });
    }

    pub fn set_secondary_display_mode(mode: i32) {
        let _ = with_activity(|env, act| {
            if mode == 0 {
                if let Ok(mut cached) = SECONDARY_FRAME_BUF.lock() {
                    *cached = None;
                }
            }
            env.call_method(act, "setSecondaryDisplayMode", "(I)V", &[JValue::Int(mode as jint)])?;
            Ok(())
        });
    }

    pub fn push_secondary_screen_frame(rgba: &[u8], width: u32, height: u32) {
        if rgba.is_empty() || width == 0 || height == 0 {
            return;
        }
        let _ = with_activity(|env, act| {
            let global_arr = {
                let mut cached = SECONDARY_FRAME_BUF.lock().unwrap_or_else(|e| e.into_inner());
                let reused = cached
                    .as_ref()
                    .and_then(|(ref_arr, len)| (*len == rgba.len()).then(|| ref_arr.clone()));
                if let Some(arr) = reused {
                    arr
                } else {
                    let local = env.new_byte_array(rgba.len() as jni::sys::jsize)?;
                    let global = env.new_global_ref(local)?;
                    *cached = Some((global.clone(), rgba.len()));
                    global
                }
            };
            let jarr: &jni::objects::JByteArray<'_> = global_arr.as_obj().into();
            // SAFETY: `jbyte` (`i8`) and `u8` share identical layout and alignment (`1`).
            let signed = unsafe {
                std::slice::from_raw_parts(rgba.as_ptr().cast::<jni::sys::jbyte>(), rgba.len())
            };
            env.set_byte_array_region(jarr, 0, signed)?;
            let call_res = env.call_method(
                act,
                "pushSecondaryScreenFrame",
                "([BII)V",
                &[
                    JValue::Object(global_arr.as_obj()),
                    JValue::Int(width as jint),
                    JValue::Int(height as jint),
                ],
            );
            drop(global_arr);
            call_res?;
            Ok(())
        });
    }

    pub fn set_task_icon(rgba: &[u8], width: u32, height: u32) {
        if rgba.is_empty() || width == 0 || height == 0 {
            return;
        }
        let _ = with_activity(|env, act| {
            let jbytes = env.byte_array_from_slice(rgba)?;
            let obj = jni::objects::JObject::from(jbytes);
            env.call_method(
                act,
                "setTaskIcon",
                "([BII)V",
                &[
                    JValue::Object(&obj),
                    JValue::Int(width as jint),
                    JValue::Int(height as jint),
                ],
            )?;
            Ok(())
        });
    }

    pub fn finish_and_exit() {
        let _ = with_activity(|env, act| {
            env.call_method(act, "finishAndExit", "()V", &[])?;
            Ok(())
        });
    }

    pub fn http_get_text(url: &str) -> Result<String, String> {
        let mut out: Option<String> = None;
        let ok = with_activity(|env, act| {
            let jurl = env.new_string(url)?;
            let res = env.call_method(
                act,
                "httpGetText",
                "(Ljava/lang/String;)Ljava/lang/String;",
                &[JValue::Object(&jurl)],
            )?;
            if let Ok(obj) = res.l() {
                if !obj.is_null() {
                    let jstr = JString::from(obj);
                    out = jstring_opt(env, &jstr);
                }
            }
            Ok(())
        });
        if !ok {
            return Err("Android Activity unavailable for network request".to_owned());
        }
        out.ok_or_else(|| "Could not fetch release info from GitHub".to_owned())
    }

    pub fn open_url(url: &str) -> bool {
        with_activity(|env, act| {
            let jurl = env.new_string(url)?;
            env.call_method(act, "openUrl", "(Ljava/lang/String;)V", &[JValue::Object(&jurl)])?;
            Ok(())
        })
    }

    pub fn app_installed_unix_secs() -> Option<u64> {
        let mut ts: i64 = 0;
        let ok = with_activity(|env, act| {
            let res = env.call_method(act, "appInstalledUnixSecs", "()J", &[])?;
            ts = res.j()?;
            Ok(())
        });
        (ok && ts > 0).then_some(ts as u64)
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_io_github_anglebrackets_uprisingrecompiled_UprisingActivity_nativeSetDataDir(
        mut env: JNIEnv<'_>,
        thiz: JObject<'_>,
        path: JString<'_>,
    ) {
        register_activity(&mut env, &thiz);
        if let Some(dir) = jstring_opt(&mut env, &path) {
            set_data_dir(PathBuf::from(dir));
        }
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_io_github_anglebrackets_uprisingrecompiled_UprisingActivity_nativeSetDriverDirs(
        mut env: JNIEnv<'_>,
        thiz: JObject<'_>,
        native_lib_dir: JString<'_>,
        driver_tmp_dir: JString<'_>,
    ) {
        register_activity(&mut env, &thiz);
        let native_dir = jstring_opt(&mut env, &native_lib_dir).map(PathBuf::from);
        let tmp_dir = jstring_opt(&mut env, &driver_tmp_dir).map(PathBuf::from);
        set_driver_dirs(native_dir, tmp_dir);
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_io_github_anglebrackets_uprisingrecompiled_UprisingActivity_nativeSetSafeInsets(
        mut env: JNIEnv<'_>,
        thiz: JObject<'_>,
        left: jfloat,
        top: jfloat,
        right: jfloat,
        bottom: jfloat,
    ) {
        register_activity(&mut env, &thiz);
        set_safe_insets(left, top, right, bottom);
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_io_github_anglebrackets_uprisingrecompiled_UprisingActivity_nativeSetLaunchRom(
        mut env: JNIEnv<'_>,
        thiz: JObject<'_>,
        path: JString<'_>,
    ) {
        register_activity(&mut env, &thiz);
        if let Some(rom) = jstring_opt(&mut env, &path) {
            set_launch_rom(PathBuf::from(rom));
        }
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_io_github_anglebrackets_uprisingrecompiled_UprisingActivity_nativeSetRlSession(
        mut env: JNIEnv<'_>,
        thiz: JObject<'_>,
        session: JString<'_>,
    ) {
        register_activity(&mut env, &thiz);
        let value = jstring_opt(&mut env, &session);
        set_rl_session(value);
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_io_github_anglebrackets_uprisingrecompiled_UprisingActivity_nativeOnTextInput(
        mut env: JNIEnv<'_>,
        thiz: JObject<'_>,
        text: JString<'_>,
    ) {
        register_activity(&mut env, &thiz);
        if let Some(s) = jstring_opt(&mut env, &text) {
            on_text_input(s);
        }
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_io_github_anglebrackets_uprisingrecompiled_UprisingActivity_nativeOnSpecialKey(
        mut env: JNIEnv<'_>,
        thiz: JObject<'_>,
        code: jint,
    ) {
        register_activity(&mut env, &thiz);
        on_special_key(code);
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_io_github_anglebrackets_uprisingrecompiled_UprisingActivity_nativeOnImeDismissed(
        mut env: JNIEnv<'_>,
        thiz: JObject<'_>,
    ) {
        register_activity(&mut env, &thiz);
        on_ime_dismissed();
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_io_github_anglebrackets_uprisingrecompiled_UprisingActivity_nativeSetGamepadConnected(
        mut env: JNIEnv<'_>,
        thiz: JObject<'_>,
        connected: jboolean,
        name: JString<'_>,
    ) {
        register_activity(&mut env, &thiz);
        let dev_name = jstring_opt(&mut env, &name);
        set_gamepad_connection(connected == JNI_TRUE, dev_name.as_deref());
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_io_github_anglebrackets_uprisingrecompiled_UprisingActivity_nativeOnGamepadButton(
        mut env: JNIEnv<'_>,
        thiz: JObject<'_>,
        keycode: jint,
        down: jboolean,
    ) {
        register_activity(&mut env, &thiz);
        on_gamepad_button(keycode, down == JNI_TRUE);
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_io_github_anglebrackets_uprisingrecompiled_UprisingActivity_nativeOnGamepadAxes(
        _env: JNIEnv<'_>,
        _thiz: JObject<'_>,
        lx: jfloat,
        ly: jfloat,
        rx: jfloat,
        ry: jfloat,
        l2: jfloat,
        r2: jfloat,
        hat_x: jfloat,
        hat_y: jfloat,
    ) {
        on_gamepad_axes(lx, ly, rx, ry, l2, r2, hat_x, hat_y);
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_io_github_anglebrackets_uprisingrecompiled_UprisingActivity_nativeOnGyroSample(
        _env: JNIEnv<'_>,
        _thiz: JObject<'_>,
        gx: jfloat,
        gy: jfloat,
        gz: jfloat,
        dt_sec: jfloat,
    ) {
        on_gyro_sample(gx, gy, gz, dt_sec);
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_io_github_anglebrackets_uprisingrecompiled_UprisingActivity_nativeOnFilePicked(
        mut env: JNIEnv<'_>,
        _thiz: JObject<'_>,
        request_id: jint,
        path: JString<'_>,
    ) {
        let picked = jstring_opt(&mut env, &path).map(PathBuf::from);
        record_picked_file(request_id, picked);
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_io_github_anglebrackets_uprisingrecompiled_UprisingActivity_nativeSetCustomDriverResult(
        mut env: JNIEnv<'_>,
        _thiz: JObject<'_>,
        path: JString<'_>,
        name: JString<'_>,
    ) {
        let drv_path = jstring_opt(&mut env, &path).map(PathBuf::from);
        let drv_name = jstring_opt(&mut env, &name);
        record_custom_driver_result(drv_path, drv_name);
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_io_github_anglebrackets_uprisingrecompiled_UprisingActivity_nativeSetSecondaryDisplayInfo(
        mut env: JNIEnv<'_>,
        thiz: JObject<'_>,
        connected: jboolean,
        width: jint,
        height: jint,
    ) {
        register_activity(&mut env, &thiz);
        set_secondary_display_info(connected == JNI_TRUE, width.max(0) as u32, height.max(0) as u32);
    }

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_io_github_anglebrackets_uprisingrecompiled_UprisingActivity_nativeOnSecondaryTouch(
        _env: JNIEnv<'_>,
        _thiz: JObject<'_>,
        down: jboolean,
        norm_x: jfloat,
        norm_y: jfloat,
    ) {
        on_secondary_touch(down == JNI_TRUE, norm_x, norm_y);
    }

    // -----------------------------------------------------------------------
    // Android Dynamic Performance Framework (ADPF) — `APerformanceHintManager`
    // Dynamically resolved from `libandroid.so` (API 33+) so Android 11/12
    // stays compatible while Android 13+ (Pixel / Tensor / Snapdragon / Dimensity)
    // gets real frame work-duration hints for the emulation + GPU threads.
    // -----------------------------------------------------------------------

    #[repr(C)]
    struct APerformanceHintManager {
        _private: [u8; 0],
    }
    #[repr(C)]
    struct APerformanceHintSession {
        _private: [u8; 0],
    }

    extern "C" {
        fn dlopen(filename: *const std::ffi::c_char, flags: std::ffi::c_int) -> *mut std::ffi::c_void;
        fn dlsym(handle: *mut std::ffi::c_void, symbol: *const std::ffi::c_char) -> *mut std::ffi::c_void;
        fn gettid() -> i32;
    }

    struct AdpfApi {
        get_manager: unsafe extern "C" fn() -> *mut APerformanceHintManager,
        create_session: unsafe extern "C" fn(
            *mut APerformanceHintManager,
            *const i32,
            usize,
            i64,
        ) -> *mut APerformanceHintSession,
        update_target: unsafe extern "C" fn(*mut APerformanceHintSession, i64) -> std::ffi::c_int,
        report_actual: unsafe extern "C" fn(*mut APerformanceHintSession, i64) -> std::ffi::c_int,
        close_session: unsafe extern "C" fn(*mut APerformanceHintSession),
    }

    struct AdpfState {
        session: *mut APerformanceHintSession,
        tids: Vec<i32>,
        target_ns: i64,
    }

    // SAFETY: `APerformanceHintSession` is strictly guarded by `ADPF_STATE`'s `Mutex`.
    unsafe impl Send for AdpfState {}

    static ADPF_API: std::sync::OnceLock<Option<AdpfApi>> = std::sync::OnceLock::new();
    static ADPF_STATE: std::sync::Mutex<AdpfState> = std::sync::Mutex::new(AdpfState {
        session: std::ptr::null_mut(),
        tids: Vec::new(),
        target_ns: 0,
    });

    fn load_adpf_api() -> Option<&'static AdpfApi> {
        ADPF_API
            .get_or_init(|| unsafe {
                // Bionic <dlfcn.h>: RTLD_NOW = 2, RTLD_LOCAL = 0.
                const RTLD_NOW: std::ffi::c_int = 2;
                let handle = dlopen(b"libandroid.so\0".as_ptr().cast::<std::ffi::c_char>(), RTLD_NOW);
                if handle.is_null() {
                    return None;
                }
                let sym = |name: &'static [u8]| -> Option<*mut std::ffi::c_void> {
                    let p = dlsym(handle, name.as_ptr().cast::<std::ffi::c_char>());
                    (!p.is_null()).then_some(p)
                };
                let get_manager = sym(b"APerformanceHint_getManager\0")?;
                let create_session = sym(b"APerformanceHint_createSession\0")?;
                let update_target = sym(b"APerformanceHint_updateTargetWorkDuration\0")?;
                let report_actual = sym(b"APerformanceHint_reportActualWorkDuration\0")?;
                let close_session = sym(b"APerformanceHint_closeSession\0")?;
                Some(AdpfApi {
                    get_manager: std::mem::transmute(get_manager),
                    create_session: std::mem::transmute(create_session),
                    update_target: std::mem::transmute(update_target),
                    report_actual: std::mem::transmute(report_actual),
                    close_session: std::mem::transmute(close_session),
                })
            })
            .as_ref()
    }

    /// Reports the emulation frame's actual and target work durations to Android ADPF,
    /// creating or refreshing the hint session with `[emu_tid, gpu_tid]` as needed.
    pub fn adpf_report_frame(gpu_tid: Option<i32>, actual_ns: i64, target_ns: i64) {
        let Some(api) = load_adpf_api() else { return };
        let target_ns = target_ns.clamp(1_000_000, 100_000_000);
        let actual_ns = actual_ns.clamp(1, 500_000_000);
        // SAFETY: `gettid` takes no arguments and returns the caller's Linux TID.
        let emu_tid = unsafe { gettid() };
        let mut desired = Vec::with_capacity(2);
        if emu_tid > 0 {
            desired.push(emu_tid);
        }
        if let Some(gtid) = gpu_tid.filter(|&t| t > 0 && t != emu_tid) {
            desired.push(gtid);
        }
        if desired.is_empty() {
            return;
        }
        let Ok(mut state) = ADPF_STATE.lock() else { return };
        if state.session.is_null() || state.tids != desired {
            if !state.session.is_null() {
                unsafe { (api.close_session)(state.session) };
                state.session = std::ptr::null_mut();
            }
            let mgr = unsafe { (api.get_manager)() };
            if mgr.is_null() {
                return;
            }
            let session = unsafe {
                (api.create_session)(mgr, desired.as_ptr(), desired.len(), target_ns)
            };
            if session.is_null() {
                return;
            }
            log::info!(
                "android ADPF: started performance hint session for tids={:?}, target={:.2}ms",
                desired,
                target_ns as f64 / 1_000_000.0
            );
            state.session = session;
            state.tids = desired;
            state.target_ns = target_ns;
        } else if state.target_ns != target_ns {
            let _ = unsafe { (api.update_target)(state.session, target_ns) };
            state.target_ns = target_ns;
        }
        let _ = unsafe { (api.report_actual)(state.session, actual_ns) };
    }

    /// Closes the active ADPF performance hint session (e.g., on background suspend).
    pub fn adpf_close() {
        let Some(api) = load_adpf_api() else { return };
        let Ok(mut state) = ADPF_STATE.lock() else { return };
        if !state.session.is_null() {
            unsafe { (api.close_session)(state.session) };
            state.session = std::ptr::null_mut();
            state.tids.clear();
            state.target_ns = 0;
        }
    }
}

#[cfg(not(target_os = "android"))]
mod imp {
    use std::path::Path;

    pub fn system_property(_name: &str) -> Option<String> {
        None
    }

    pub fn open_saf_document(_request_id: i32, _mime_filter: &str, _subdir_hint: &str) -> bool {
        false
    }

    pub fn open_custom_driver_picker() -> bool {
        false
    }

    pub fn share_log_file(_path: &Path) -> bool {
        false
    }

    pub fn export_file_to_user(_path: &Path, _suggested_name: &str, _mime_type: &str) -> bool {
        false
    }

    pub fn copy_to_clipboard(_text: &str) -> bool {
        false
    }

    pub fn set_gyro_enabled(_enabled: bool) {}

    pub fn set_soft_keyboard_visible(_show: bool) {}

    pub fn vibrate_ms(_ms: u32) {}

    pub fn set_orientation_mode(_mode: i32) {}

    pub fn set_secondary_display_mode(_mode: i32) {}

    pub fn push_secondary_screen_frame(_rgba: &[u8], _width: u32, _height: u32) {}

    pub fn set_task_icon(_rgba: &[u8], _width: u32, _height: u32) {}

    pub fn finish_and_exit() {}

    pub fn http_get_text(_url: &str) -> Result<String, String> {
        Err("Not running on Android".to_owned())
    }

    pub fn open_url(_url: &str) -> bool {
        false
    }

    pub fn app_installed_unix_secs() -> Option<u64> {
        None
    }

    pub fn adpf_report_frame(_gpu_tid: Option<i32>, _actual_ns: i64, _target_ns: i64) {}

    pub fn adpf_close() {}
}

pub use imp::{
    adpf_close, adpf_report_frame, app_installed_unix_secs, copy_to_clipboard, export_file_to_user,
    finish_and_exit, http_get_text, open_custom_driver_picker, open_saf_document, open_url,
    push_secondary_screen_frame, set_gyro_enabled, set_orientation_mode,
    set_secondary_display_mode, set_soft_keyboard_visible, set_task_icon, share_log_file,
    system_property, vibrate_ms,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_android_controller_buttons_and_back() {
        set_gamepad_connection(false, None);
        let _ = poll_back_pressed();

        // Phone Back sets `back_pressed` without marking a physical controller active.
        on_gamepad_button(keycode::BACK, true);
        on_gamepad_button(keycode::BACK, false);
        assert!(poll_back_pressed());
        assert!(!poll_back_pressed());
        assert!(gamepad_state().is_none());

        // Real controller buttons mark physical controller active and preserve simultaneous presses.
        on_gamepad_button(keycode::BUTTON_A, true);
        on_gamepad_button(keycode::DPAD_UP, true);
        let state = gamepad_state().expect("physical gamepad should be active");
        assert!(state.buttons.contains(Button::South));
        assert!(state.buttons.contains(Button::DPadUp));

        on_gamepad_button(keycode::BUTTON_A, false);
        let state = gamepad_state().expect("gamepad remains active");
        assert!(!state.buttons.contains(Button::South));
        assert!(state.buttons.contains(Button::DPadUp));

        // Analog triggers and inverted Android Y sticks map cleanly into `HidGamepadState`.
        on_gamepad_axes(0.8, -0.6, -0.4, -0.5, 0.0, 0.9, 1.0, 0.0);
        let state = gamepad_state().expect("gamepad axes updated");
        assert!((state.left_stick.0 - 0.8).abs() < 1e-4);
        assert!((state.left_stick.1 - 0.6).abs() < 1e-4, "+y must point up");
        assert!((state.right_stick.1 - 0.5).abs() < 1e-4, "+y must point up");
        assert!(state.buttons.contains(Button::RightTrigger2));
        assert!(state.buttons.contains(Button::DPadRight));

        set_gamepad_connection(false, None);
    }

    #[test]
    fn android_gyro_integrates_after_calibration() {
        recalibrate_gyro();
        // Complete static calibration (>= 0.45 s and >= 30 samples).
        for _ in 0..35 {
            on_gyro_sample(0.01, -0.01, 0.0, 1.0 / 60.0);
        }
        let d0 = take_gyro_delta();
        assert_eq!(d0.yaw_right_turns, 0.0);
        assert_eq!(d0.pitch_up_turns, 0.0);

        // Rotate right (+1.0 rad/s ~ 57.3 deg/s) and pitch up (+0.5 rad/s) for 0.02 s.
        on_gyro_sample(0.5, 1.0, 0.0, 0.02);
        let d1 = take_gyro_delta();
        assert!(d1.yaw_right_turns > 0.0, "yaw={}", d1.yaw_right_turns);
        assert!(d1.pitch_up_turns > 0.0, "pitch={}", d1.pitch_up_turns);
    }

    #[test]
    fn android_ime_text_and_special_keys_drain_in_fifo_order() {
        let _ = take_ime_events();

        on_text_input(String::new());
        on_text_input("Pit".to_owned());
        on_special_key(keycode::DEL);
        on_text_input("★".to_owned());
        on_special_key(keycode::ENTER);
        on_special_key(keycode::ESCAPE);

        assert_eq!(
            take_ime_events(),
            vec![
                AndroidImeEvent::Text("Pit".to_owned()),
                AndroidImeEvent::SpecialKey(keycode::DEL),
                AndroidImeEvent::Text("★".to_owned()),
                AndroidImeEvent::SpecialKey(keycode::ENTER),
                AndroidImeEvent::SpecialKey(keycode::ESCAPE),
            ]
        );
        assert!(take_ime_events().is_empty());
    }

    #[test]
    fn android_safe_insets_sanitizes_and_stores_dp() {
        set_safe_insets(32.5, 0.0, 16.0, 4.0);
        assert_eq!(safe_insets(), [32.5, 0.0, 16.0, 4.0]);

        set_safe_insets(-10.0, f32::NAN, f32::INFINITY, 12.0);
        assert_eq!(safe_insets(), [0.0, 0.0, 0.0, 12.0]);

        set_safe_insets(0.0, 0.0, 0.0, 0.0);
        assert_eq!(safe_insets(), [0.0; 4]);
    }

    #[test]
    fn android_launch_rom_sets_overwrites_and_takes_once() {
        let _ = take_launch_rom();
        assert!(take_launch_rom().is_none());

        set_launch_rom(PathBuf::from("/sdcard/ROMs/kiu.3ds"));
        set_launch_rom(PathBuf::from("/sdcard/ROMs/kiu_usa.cci"));
        assert_eq!(take_launch_rom(), Some(PathBuf::from("/sdcard/ROMs/kiu_usa.cci")));
        assert!(take_launch_rom().is_none());
    }

    #[test]
    fn android_rl_session_trims_and_clears_blank() {
        set_rl_session(Some("  tcp:41234:abc123  ".into()));
        assert_eq!(rl_session().as_deref(), Some("tcp:41234:abc123"));

        set_rl_session(Some("   ".into()));
        assert_eq!(rl_session(), None);

        set_rl_session(None);
        assert_eq!(rl_session(), None);
    }
}

//! one Vulkan device for the renderer and the presenter, when they would
//! pick the same GPU, so the screens the renderer draws are shown straight
//! from its images rather than copied out to the host and up again.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::RwLock;

use ash::vk;

pub use crate::backend::VulkanCompatInfo;

static CUSTOM_DRIVER: RwLock<(Option<PathBuf>, Option<String>)> = RwLock::new((None, None));
static ANDROID_DRIVER_DIRS: RwLock<(Option<PathBuf>, Option<PathBuf>)> = RwLock::new((None, None));
static ACTIVE_CUSTOM_DRIVER_NAME: RwLock<Option<String>> = RwLock::new(None);
static FORCE_VK11_FALLBACK: AtomicBool = AtomicBool::new(false);

/// Configures Android's `applicationInfo.nativeLibraryDir` and writable internal
/// driver directory (e.g. `<internal_files_dir>/drivers`) for `libadrenotools`.
pub fn set_android_driver_dirs(native_lib_dir: Option<PathBuf>, driver_tmp_dir: Option<PathBuf>) {
    if let Ok(mut guard) = ANDROID_DRIVER_DIRS.write() {
        *guard = (native_lib_dir, driver_tmp_dir);
    }
}

#[cfg_attr(not(any(target_os = "android", test)), allow(dead_code))]
fn configured_android_driver_dirs() -> (Option<PathBuf>, Option<PathBuf>) {
    let (mut native_lib_dir, mut driver_tmp_dir) = ANDROID_DRIVER_DIRS
        .read()
        .ok()
        .map(|g| g.clone())
        .unwrap_or((None, None));
    if native_lib_dir.is_none() {
        native_lib_dir = std::env::var_os("ZAKURO_ANDROID_NATIVE_LIB_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
    }
    if driver_tmp_dir.is_none() {
        driver_tmp_dir = std::env::var_os("ZAKURO_ANDROID_DRIVER_TMP_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
    }
    (native_lib_dir, driver_tmp_dir)
}

/// Configures an optional custom Vulkan driver `.so` path (e.g. Adreno Turnip on Android).
pub fn set_custom_vulkan_driver(path: Option<PathBuf>) {
    set_custom_vulkan_driver_with_name(path, None);
}

/// Configures an optional custom Vulkan driver `.so` path together with a friendly display name.
pub fn set_custom_vulkan_driver_with_name(path: Option<PathBuf>, name: Option<String>) {
    if let Ok(mut guard) = CUSTOM_DRIVER.write() {
        *guard = (path, name);
    }
}

/// Forces the Vulkan 1.1 compatibility fallback path (`VK_KHR_dynamic_rendering` +
/// `VK_KHR_synchronization2` + descriptor pool allocation) for testing or driver workarounds.
pub fn set_force_vk11_fallback(force: bool) {
    FORCE_VK11_FALLBACK.store(force, Ordering::Relaxed);
}

pub(crate) fn force_vk11_fallback() -> bool {
    FORCE_VK11_FALLBACK.load(Ordering::Relaxed)
        || std::env::var("ZAKURO_FORCE_VK11_FALLBACK")
            .ok()
            .as_deref()
            .is_some_and(|v| matches!(v.trim(), "1" | "true" | "yes"))
}

pub(crate) fn active_custom_driver_name() -> Option<String> {
    ACTIVE_CUSTOM_DRIVER_NAME.read().ok().and_then(|g| g.clone())
}

fn configured_custom_driver() -> Option<(PathBuf, Option<String>)> {
    if let Ok(guard) = CUSTOM_DRIVER.read() {
        if let Some(path) = &guard.0 {
            return Some((path.clone(), guard.1.clone()));
        }
    }
    std::env::var_os("ZAKURO_VK_DRIVER")
        .filter(|v| !v.is_empty())
        .map(|v| (PathBuf::from(v), None))
}

fn set_active_custom_driver_name(name: Option<String>) {
    if let Ok(mut guard) = ACTIVE_CUSTOM_DRIVER_NAME.write() {
        *guard = name;
    }
}

/// a device, the instance it came from and its one queue, gone once the
/// last of the renderer and the presenter lets go of it. the queue is shared,
/// and each locks it, see queue_lock, to submit.
pub struct SharedDevice {
    pub(crate) _entry: ash::Entry,
    pub(crate) instance: ash::Instance,
    pub(crate) physical: vk::PhysicalDevice,
    pub(crate) family: u32,
    pub(crate) device: ash::Device,
    pub(crate) queue: vk::Queue,
    /// held while the queue is submitted to or presented on: the renderer
    /// works on a thread of its own, the presenter on the window's.
    pub(crate) queue_lock: std::sync::Arc<std::sync::Mutex<()>>,
    /// whether the device does logic ops, and counts pipeline statistics.
    pub(crate) logic_ops: bool,
    pub(crate) statistics: bool,
    /// VK_EXT_depth_range_unrestricted: a viewport depth range past 0..1,
    /// so a depth map the viewport can't otherwise hold stays out of the
    /// fragment shader (which writing depth would cost the early depth test)
    pub(crate) unrestricted_depth: bool,
    /// the blend state draws set as they go.
    pub(crate) dynamic: crate::raster::hardware::Dynamic,
    /// maximum supported sampler anisotropy (`1.0` when unsupported).
    pub(crate) max_anisotropy: f32,
    /// Active Vulkan compatibility & custom driver status.
    pub(crate) compat: VulkanCompatInfo,
    /// Whether `VK_KHR_dynamic_rendering` extension dispatch is used instead of core 1.3.
    pub(crate) use_khr_dynamic_rendering: bool,
    /// Whether `VK_KHR_synchronization2` extension dispatch is used instead of core 1.3.
    pub(crate) use_khr_synchronization2: bool,
    /// Whether `VK_EXT_extended_dynamic_state` extension dispatch is used instead of core 1.3.
    pub(crate) use_ext_extended_dynamic_state: bool,
    /// Whether `FAIL_ON_PIPELINE_COMPILE_REQUIRED` is supported (core 1.3 or `VK_EXT_pipeline_creation_cache_control`).
    pub(crate) cache_control: bool,
    /// Whether `VK_KHR_push_descriptor` is active (false uses rotating `DescriptorPool` fallback).
    pub(crate) use_push_descriptor: bool,
    /// Whether `VK_KHR/EXT_present_mode_fifo_latest_ready` was enabled on this device.
    pub(crate) fifo_latest_ready: bool,
    /// Whether hardware `tessellation_shader` feature was enabled on this device.
    pub(crate) tessellation_shader: bool,
}

impl SharedDevice {
    /// a device on the GPU the renderer would pick, with no presenter, to
    /// time showing the screens straight from the GPU without a window.
    pub fn new() -> Result<SharedDevice, String> {
        crate::raster::hardware::own_device()
    }

    /// Returns the Vulkan API / compatibility status for this shared device.
    pub fn compat_info(&self) -> &VulkanCompatInfo {
        &self.compat
    }
}

impl std::fmt::Debug for SharedDevice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedDevice").field("family", &self.family).finish_non_exhaustive()
    }
}

impl Drop for SharedDevice {
    fn drop(&mut self) {
        // SAFETY: whoever made something from the device destroyed it before
        // letting go, the surface of the instance went with the presenter
        unsafe {
            let _ = self.device.device_wait_idle();
            self.device.destroy_device(None);
            self.instance.destroy_instance(None);
        }
    }
}

/// Ordered macOS MoltenVK / Vulkan loader candidate paths probed before
/// falling back to `ash::Entry::load()`.
#[cfg(any(target_os = "macos", test))]
fn macos_loader_candidates(exe_dir: Option<&std::path::Path>) -> Vec<std::path::PathBuf> {
    let mut candidates = Vec::with_capacity(7);
    if let Some(dir) = exe_dir {
        // Inside a `.app` bundle (`Contents/MacOS/../Frameworks/...`) — direct
        // MoltenVK loading requires no `VkLayer` / ICD JSON configuration.
        candidates.push(dir.join("../Frameworks/libMoltenVK.dylib"));
        candidates.push(dir.join("../Frameworks/libvulkan.1.dylib"));
        candidates.push(dir.join("libMoltenVK.dylib"));
    }
    candidates.push(std::path::PathBuf::from("libMoltenVK.dylib"));
    candidates.push(std::path::PathBuf::from("libvulkan.1.dylib"));
    candidates.push(std::path::PathBuf::from("/opt/homebrew/lib/libMoltenVK.dylib"));
    candidates.push(std::path::PathBuf::from("/usr/local/lib/libMoltenVK.dylib"));
    candidates
}

#[cfg(all(not(target_os = "horizon"), any(target_os = "macos", test)))]
fn load_vulkan_from_candidates(candidates: &[std::path::PathBuf]) -> Result<ash::Entry, String> {
    for path in candidates {
        // SAFETY: probing a Vulkan / MoltenVK shared library from standard bundle
        // or system paths.
        match unsafe { ash::Entry::load_from(path) } {
            Ok(entry) => {
                log::info!("loaded Vulkan library from {}", path.display());
                return Ok(entry);
            }
            Err(error) => {
                log::debug!("Vulkan library probe failed for {}: {error}", path.display());
            }
        }
    }
    // SAFETY: falls back to ash's default Vulkan loader search.
    let entry = unsafe { ash::Entry::load() }.map_err(|e| format!("no Vulkan loader, {e}"))?;
    log::info!("loaded Vulkan library via default loader");
    Ok(entry)
}

/// Loads the Vulkan entry points: static linked driver on Horizon, optional custom
/// Vulkan driver (`set_custom_vulkan_driver` / `ZAKURO_VK_DRIVER`), bundled MoltenVK
/// discovery on macOS, or the system loader elsewhere.
pub(crate) fn load_vulkan_entry() -> Result<ash::Entry, String> {
    set_active_custom_driver_name(None);
    #[cfg(target_os = "horizon")]
    {
        log::info!("loaded linked Horizon Vulkan driver");
        Ok(ash::Entry::linked())
    }
    #[cfg(not(target_os = "horizon"))]
    {
        if let Some((path, friendly_name)) = configured_custom_driver() {
            let display_name = friendly_name.unwrap_or_else(|| {
                path.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string())
            });
            #[cfg(target_os = "android")]
            {
                let (native_lib_dir, driver_tmp_dir) = configured_android_driver_dirs();
                match crate::adrenotools::open_custom_vulkan(
                    &path,
                    native_lib_dir.as_deref(),
                    driver_tmp_dir.as_deref(),
                ) {
                    Ok(entry) => {
                        set_active_custom_driver_name(Some(display_name.clone()));
                        log::info!(
                            "loaded custom Vulkan driver '{}' via libadrenotools from {}",
                            display_name,
                            path.display()
                        );
                        return Ok(entry);
                    }
                    Err(error) => {
                        log::warn!(
                            "libadrenotools custom Vulkan driver load failed for {} ({error}); trying direct load_from fallback",
                            path.display()
                        );
                    }
                }
            }
            // SAFETY: attempting to load user-specified Vulkan ICD / driver `.so` directly.
            match unsafe { ash::Entry::load_from(&path) } {
                Ok(entry) => {
                    set_active_custom_driver_name(Some(display_name.clone()));
                    log::info!(
                        "loaded custom Vulkan driver '{}' from {}",
                        display_name,
                        path.display()
                    );
                    return Ok(entry);
                }
                Err(error) => {
                    log::warn!(
                        "custom Vulkan driver {} failed to load ({error}); falling back to system Vulkan loader",
                        path.display()
                    );
                }
            }
        }
        #[cfg(target_os = "macos")]
        {
            // Configure MoltenVK performance defaults before loading libMoltenVK.dylib
            // unless the user explicitly set them in the environment.
            for (key, value) in [
                ("MVK_CONFIG_FAST_MATH_ENABLED", "1"),
                ("MVK_CONFIG_USE_METAL_ARGUMENT_BUFFERS", "1"),
                ("MVK_CONFIG_SYNCHRONOUS_QUEUE_SUBMITS", "0"),
                ("MVK_CONFIG_RESUME_LOST_DEVICE", "1"),
                ("MVK_CONFIG_SHOULD_MAXIMIZE_CONCURRENT_COMPILATION", "1"),
            ] {
                if std::env::var_os(key).is_none() {
                    // SAFETY: called once on the main thread before Vulkan/MoltenVK initialization.
                    unsafe { std::env::set_var(key, value) };
                }
            }
            let exe = std::env::current_exe().ok();
            let exe_dir = exe.as_deref().and_then(std::path::Path::parent);
            let candidates = macos_loader_candidates(exe_dir);
            return load_vulkan_from_candidates(&candidates);
        }
        #[cfg(not(target_os = "macos"))]
        {
            // SAFETY: loads the system's Vulkan library (`libvulkan.so` on Android / Linux).
            let entry = unsafe { ash::Entry::load() }.map_err(|e| format!("no Vulkan loader, {e}"))?;
            log::info!("loaded Vulkan library via system loader");
            Ok(entry)
        }
    }
}

/// Queries the loader's Vulkan instance API version, clamped to `[1.1, 1.3]`
/// (or forced to Vulkan 1.1 when `ZAKURO_FORCE_VK11_FALLBACK=1` / `set_force_vk11_fallback(true)`).
pub(crate) fn query_instance_api_version(entry: &ash::Entry) -> u32 {
    if force_vk11_fallback() {
        log::info!("Vulkan 1.1 compatibility fallback forced");
        return vk::API_VERSION_1_1;
    }
    // SAFETY: `try_enumerate_instance_version` safely queries loader API version before instance creation.
    let loader_ver = unsafe { entry.try_enumerate_instance_version() }
        .ok()
        .flatten()
        .unwrap_or(vk::API_VERSION_1_1);
    let major = vk::api_version_major(loader_ver);
    let minor = vk::api_version_minor(loader_ver);
    if major > 1 || (major == 1 && minor >= 3) {
        vk::API_VERSION_1_3
    } else if major == 1 && minor == 2 {
        vk::API_VERSION_1_2
    } else {
        vk::API_VERSION_1_1
    }
}

/// Returns `VK_LAYER_KHRONOS_validation` if debug assertions or `ZAKURO_VK_VALIDATION=1`
/// are active and the layer is present on the system.
pub(crate) fn validation_layers(entry: &ash::Entry) -> Vec<*const std::ffi::c_char> {
    let env = std::env::var("ZAKURO_VK_VALIDATION").ok();
    if matches!(env.as_deref().map(str::trim), Some("0" | "false" | "no")) {
        return Vec::new();
    }
    let env_on = matches!(env.as_deref().map(str::trim), Some("1" | "true" | "yes"));
    if !cfg!(debug_assertions) && !env_on {
        return Vec::new();
    }
    let layer = c"VK_LAYER_KHRONOS_validation";
    // SAFETY: queries instance layer properties from the loaded Vulkan entry.
    let available = unsafe { entry.enumerate_instance_layer_properties() }.unwrap_or_default();
    let has_layer = available
        .iter()
        .any(|props| props.layer_name_as_c_str() == Ok(layer));
    if has_layer {
        log::info!("enabling VK_LAYER_KHRONOS_validation");
        vec![layer.as_ptr()]
    } else {
        if env_on {
            log::warn!("ZAKURO_VK_VALIDATION=1 requested, but VK_LAYER_KHRONOS_validation is unavailable");
        }
        Vec::new()
    }
}

/// Enables `VK_KHR_portability_enumeration` and returns
/// `vk::InstanceCreateFlags::ENUMERATE_PORTABILITY_KHR` when the loader
/// advertises the extension (required to enumerate MoltenVK devices on macOS).
pub(crate) fn enable_portability_enumeration(
    entry: &ash::Entry,
    extensions: &mut Vec<*const std::ffi::c_char>,
) -> vk::InstanceCreateFlags {
    // SAFETY: queries instance extensions from the loaded Vulkan entry.
    let available = unsafe { entry.enumerate_instance_extension_properties(None) }.unwrap_or_default();
    let portability = ash::khr::portability_enumeration::NAME;
    let supported = available
        .iter()
        .any(|ext| ext.extension_name_as_c_str() == Ok(portability));
    if supported {
        let already_present = extensions
            .iter()
            .any(|&ptr| unsafe { std::ffi::CStr::from_ptr(ptr) } == portability);
        if !already_present {
            extensions.push(portability.as_ptr());
        }
        vk::InstanceCreateFlags::ENUMERATE_PORTABILITY_KHR
    } else {
        vk::InstanceCreateFlags::empty()
    }
}

/// `VK_PRESENT_MODE_FIFO_LATEST_READY_EXT` / `VK_PRESENT_MODE_FIFO_LATEST_READY_KHR`
/// (`1000361000`): tear-free VSync that dequeues up to the newest ready image at VBlank,
/// cutting 1-2 frames of queued `FIFO` latency on drivers without `MAILBOX` (e.g. AMD Windows).
pub(crate) const PRESENT_MODE_FIFO_LATEST_READY: vk::PresentModeKHR =
    vk::PresentModeKHR::from_raw(1_000_361_000);
const STYPE_PRESENT_MODE_FIFO_LATEST_READY_FEATURES: vk::StructureType =
    vk::StructureType::from_raw(1_000_361_000);
const EXT_FIFO_LATEST_READY_KHR: &std::ffi::CStr = c"VK_KHR_present_mode_fifo_latest_ready";
const EXT_FIFO_LATEST_READY_EXT: &std::ffi::CStr = c"VK_EXT_present_mode_fifo_latest_ready";

/// `VkPhysicalDevicePresentModeFifoLatestReadyFeaturesEXT` / `...KHR`.
#[repr(C)]
pub(crate) struct PhysicalDevicePresentModeFifoLatestReadyFeatures {
    pub s_type: vk::StructureType,
    pub p_next: *mut std::ffi::c_void,
    pub present_mode_fifo_latest_ready: vk::Bool32,
}

impl Default for PhysicalDevicePresentModeFifoLatestReadyFeatures {
    fn default() -> Self {
        Self {
            s_type: STYPE_PRESENT_MODE_FIFO_LATEST_READY_FEATURES,
            p_next: std::ptr::null_mut(),
            present_mode_fifo_latest_ready: vk::FALSE,
        }
    }
}

// SAFETY: Matches the exact Vulkan `VkPhysicalDevicePresentModeFifoLatestReadyFeaturesEXT` ABI
// (`sType = 1000361000`, `pNext`, `VkBool32 presentModeFifoLatestReady`).
unsafe impl vk::ExtendsDeviceCreateInfo for PhysicalDevicePresentModeFifoLatestReadyFeatures {}
unsafe impl vk::ExtendsPhysicalDeviceFeatures2 for PhysicalDevicePresentModeFifoLatestReadyFeatures {}

/// Returns the device extension name to enable for `VK_PRESENT_MODE_FIFO_LATEST_READY`
/// when the physical device advertises either the KHR or EXT extension and reports
/// `presentModeFifoLatestReady == VK_TRUE`.
pub(crate) fn query_fifo_latest_ready_extension(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
) -> Option<&'static std::ffi::CStr> {
    // SAFETY: `physical` came from `instance`.
    let props = unsafe { instance.get_physical_device_properties(physical) };
    if props.api_version < vk::API_VERSION_1_1 {
        return None;
    }
    let available = unsafe { instance.enumerate_device_extension_properties(physical) }.unwrap_or_default();
    let ext_name = [EXT_FIFO_LATEST_READY_KHR, EXT_FIFO_LATEST_READY_EXT]
        .into_iter()
        .find(|&want| available.iter().any(|e| e.extension_name_as_c_str() == Ok(want)))?;
    let mut feat = PhysicalDevicePresentModeFifoLatestReadyFeatures::default();
    let mut features2 = vk::PhysicalDeviceFeatures2::default().push_next(&mut feat);
    // SAFETY: Vulkan >= 1.1 verified above and `feat` lives across the call.
    unsafe { instance.get_physical_device_features2(physical, &mut features2) };
    (feat.present_mode_fifo_latest_ready == vk::TRUE).then_some(ext_name)
}

/// Appends `VK_KHR_portability_subset` to `extensions` whenever the physical
/// device advertises it (required by the Vulkan spec for MoltenVK devices).
pub(crate) fn enable_portability_subset(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    extensions: &mut Vec<*const std::ffi::c_char>,
) {
    // SAFETY: `physical` came from `instance`.
    let available = unsafe { instance.enumerate_device_extension_properties(physical) }.unwrap_or_default();
    let portability = ash::khr::portability_subset::NAME;
    let supported = available
        .iter()
        .any(|ext| ext.extension_name_as_c_str() == Ok(portability));
    if supported {
        let already_present = extensions
            .iter()
            .any(|&ptr| unsafe { std::ffi::CStr::from_ptr(ptr) } == portability);
        if !already_present {
            extensions.push(portability.as_ptr());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::macos_loader_candidates;

    #[test]
    fn macos_loader_candidates_follow_required_probe_order() {
        let exe_dir = Path::new("/Applications/Zakuro.app/Contents/MacOS");
        let candidates = macos_loader_candidates(Some(exe_dir));
        assert_eq!(
            candidates,
            vec![
                PathBuf::from("/Applications/Zakuro.app/Contents/MacOS/../Frameworks/libMoltenVK.dylib"),
                PathBuf::from("/Applications/Zakuro.app/Contents/MacOS/../Frameworks/libvulkan.1.dylib"),
                PathBuf::from("/Applications/Zakuro.app/Contents/MacOS/libMoltenVK.dylib"),
                PathBuf::from("libMoltenVK.dylib"),
                PathBuf::from("libvulkan.1.dylib"),
                PathBuf::from("/opt/homebrew/lib/libMoltenVK.dylib"),
                PathBuf::from("/usr/local/lib/libMoltenVK.dylib"),
            ]
        );

        assert_eq!(
            macos_loader_candidates(None),
            vec![
                PathBuf::from("libMoltenVK.dylib"),
                PathBuf::from("libvulkan.1.dylib"),
                PathBuf::from("/opt/homebrew/lib/libMoltenVK.dylib"),
                PathBuf::from("/usr/local/lib/libMoltenVK.dylib"),
            ]
        );

        #[cfg(not(target_os = "horizon"))]
        {
            let _probe: fn(&[PathBuf]) -> Result<ash::Entry, String> = super::load_vulkan_from_candidates;
        }
    }

    #[test]
    fn vulkan_compat_info_summary_formats_clearly() {
        use super::VulkanCompatInfo;

        assert_eq!(
            VulkanCompatInfo::default().summary(),
            "Vulkan 1.3 (native)"
        );
        assert_eq!(
            VulkanCompatInfo {
                api_version: (1, 1),
                using_compat_fallback: true,
                using_descriptor_pool_fallback: true,
                custom_driver_name: None,
            }
            .summary(),
            "Vulkan 1.1 (compatibility fallback)"
        );
        assert_eq!(
            VulkanCompatInfo {
                api_version: (1, 3),
                using_compat_fallback: false,
                using_descriptor_pool_fallback: false,
                custom_driver_name: Some("Turnip".into()),
            }
            .summary(),
            "Custom driver: Turnip (Vulkan 1.3)"
        );
    }

    #[test]
    fn android_driver_dirs_roundtrip() {
        use super::{configured_android_driver_dirs, set_android_driver_dirs};

        let native = PathBuf::from("/data/app/uprising/lib/arm64");
        let tmp = PathBuf::from("/data/user/0/uprising/files/drivers");
        set_android_driver_dirs(Some(native.clone()), Some(tmp.clone()));
        assert_eq!(configured_android_driver_dirs(), (Some(native), Some(tmp)));
        set_android_driver_dirs(None, None);
    }
}

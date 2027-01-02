//! Privacy-strict OS media, slideshow, display-power, and sleep->shutdown capability probes
//! for WattPulse Plan v2.
//!
//! Privacy boundary:
//! - Inspects ONLY PIDs, process tree (`parent_map` + `exe_by_pid`), WASAPI `AudioSessionState`,
//!   mute boolean, float audio peak (`0.0..=1.0`), WinRT GSMTC `SourceAppUserModelId` +
//!   `PlaybackStatus` + `PlaybackType`, window visibility (`IsWindowVisible` && `!IsIconic`),
//!   app-specific slideshow window class (`screenClass` / `WppSlideShowWnd`),
//!   `SHQueryUserNotificationState` (`QUNS_PRESENTATION_MODE`), and per-PID
//!   `gpu_video_decode_by_pid`.
//! - NEVER reads window titles, media titles/artists/thumbnails, URLs, or audio/video buffers.
//! - NEVER modifies OS Power Plan timeouts (`PowerCreateRequest` + `PowerRequestDisplayRequired` only).

use std::collections::{HashMap, HashSet};

use crate::app_catalog::{canonicalize_app_identity, CanonicalAppIdentity};
use crate::idle_policy::{AUDIO_PEAK_THRESHOLD, DISPLAY_OFF_CONFIRMATION_UNAVAILABLE};
use crate::types::{AppLiveMetric, AppMediaActivitySample, SleepToShutdownCapability};

/// Result of reconciling the display-only native request, not a claim that the
/// physical display is on. Unknown means a native release/lock could not be verified.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayRequestOutcome {
    pub active: Option<bool>,
    pub retry: bool,
    pub failure: Option<(&'static str, Option<i32>)>,
}

impl DisplayRequestOutcome {
    pub fn confirmed(active: bool) -> Self {
        Self { active: Some(active), retry: false, failure: None }
    }

    pub fn unsupported(required: bool) -> Self {
        if required {
            Self { active: Some(false), retry: false, failure: Some(("unsupported", None)) }
        } else {
            Self::confirmed(false)
        }
    }
}

// Keep the OS operations behind a testable, display-only handle lifecycle. A
// request count is incremented at most once per live handle and never on error.
#[cfg(any(windows, test))]
trait DisplayRequestBackend<H: Copy> {
    fn create(&mut self) -> Result<H, i32>;
    fn set(&mut self, handle: H) -> Result<(), i32>;
    fn clear(&mut self, handle: H) -> Result<(), i32>;
    fn close(&mut self, handle: H) -> Result<(), i32>;
}

#[cfg(any(windows, test))]
struct DisplayRequestLifecycle<H: Copy> {
    handle: Option<H>,
    is_set: bool,
    release_uncertain: bool,
    close_pending: bool,
}

#[cfg(any(windows, test))]
impl<H: Copy> DisplayRequestLifecycle<H> {
    fn new() -> Self {
        Self { handle: None, is_set: false, release_uncertain: false, close_pending: false }
    }

    fn sync(&mut self, required: bool, backend: &mut impl DisplayRequestBackend<H>) -> DisplayRequestOutcome {
        if !required || self.release_uncertain || self.close_pending {
            let released = self.release(backend);
            if !required || released.retry {
                return released;
            }
            // A previous release or close failed. Reacquire on a later bounded
            // retry; never reuse a handle pending cleanup.
            return DisplayRequestOutcome { retry: true, ..released };
        }
        if self.is_set {
            return DisplayRequestOutcome::confirmed(true);
        }
        let handle = match self.handle {
            Some(handle) => handle,
            None => match backend.create() {
                Ok(handle) => { self.handle = Some(handle); handle }
                Err(code) => return DisplayRequestOutcome {
                    active: Some(false), retry: true, failure: Some(("create", Some(code))),
                },
            },
        };
        match backend.set(handle) {
            Ok(()) => {
                self.is_set = true;
                DisplayRequestOutcome::confirmed(true)
            }
            Err(code) => DisplayRequestOutcome {
                active: Some(false), retry: true, failure: Some(("set", Some(code))),
            },
        }
    }

    fn release(&mut self, backend: &mut impl DisplayRequestBackend<H>) -> DisplayRequestOutcome {
        let Some(handle) = self.handle else {
            return DisplayRequestOutcome::confirmed(false);
        };
        let mut failure = None;
        if self.is_set {
            match backend.clear(handle) {
                Ok(()) => { self.is_set = false; self.release_uncertain = false; }
                Err(code) => {
                    failure = Some(("clear", Some(code)));
                    self.release_uncertain = true;
                }
            }
        }
        // PowerCreateRequest documents CloseHandle as cleanup for the request
        // object. This also bounds failed-set resources and is a fallback if
        // clearing a live request fails. Never forget a failed close.
        match backend.close(handle) {
            Ok(()) => {
                self.handle = None;
                self.is_set = false;
                self.release_uncertain = false;
                self.close_pending = false;
                DisplayRequestOutcome { active: Some(false), retry: false, failure }
            }
            Err(code) => {
                self.close_pending = true;
                DisplayRequestOutcome {
                    active: if self.release_uncertain { None } else { Some(false) },
                    retry: true,
                    failure: Some(("close", Some(code))),
                }
            },
        }
    }
}

pub const AUDIO_DEBOUNCE_MS: i64 = 4_500;
const AUDIO_HISTORY_PRUNE_MS: i64 = 60_000;

pub fn unavailable_display_confirmation() -> SleepToShutdownCapability {
    SleepToShutdownCapability {
        supported: false,
        code: DISPLAY_OFF_CONFIRMATION_UNAVAILABLE.into(),
        reason_vi: "Không xác nhận được màn hình đã tắt trên thiết bị này. Chuỗi tắt màn hình rồi Ngủ hoặc Tắt máy chỉ chạy trong chế độ diễn tập.".into(),
    }
}

pub fn is_console_display_off(state: u8) -> bool {
    // GUID_CONSOLE_DISPLAY_STATE: off=0, on=1, dimmed=2.
    state == 0
}

/// Pure classification of OS sleep & RTC wake capabilities for `Sleep -> Shutdown`.
/// When `wake_scheduler_implemented` is `false`, honestly reports `supported: false`
/// (`unsupported_wake_scheduler_unavailable`) even on S3 + RTC hardware so the UI
/// never promises an unimplemented wake-timer shutdown transition.
pub fn classify_power_capabilities(
    aoac: bool,
    system_s3: bool,
    rtc_wake_supports_s3: bool,
    wake_scheduler_implemented: bool,
) -> SleepToShutdownCapability {
    if aoac {
        SleepToShutdownCapability {
            supported: false,
            code: "unsupported_modern_standby_s0ix".into(),
            reason_vi: "Máy đang dùng Modern Standby (S0ix) — Windows không đảm bảo đánh thức từ Ngủ để Tắt máy. Hãy tắt Ngủ để dùng nhánh Bỏ qua Ngủ → Tắt máy trực tiếp.".into(),
        }
    } else if !system_s3 {
        SleepToShutdownCapability {
            supported: false,
            code: "unsupported_no_s3".into(),
            reason_vi: "Máy không hỗ trợ trạng thái Ngủ S3. Hãy tắt Ngủ để dùng nhánh Bỏ qua Ngủ → Tắt máy trực tiếp.".into(),
        }
    } else if !rtc_wake_supports_s3 {
        SleepToShutdownCapability {
            supported: false,
            code: "unsupported_no_rtc_wake".into(),
            reason_vi: "Phần cứng không hỗ trợ hẹn giờ RTC đánh thức từ S3. Hãy tắt Ngủ để dùng nhánh Bỏ qua Ngủ → Tắt máy trực tiếp.".into(),
        }
    } else if !wake_scheduler_implemented {
        SleepToShutdownCapability {
            supported: false,
            code: "unsupported_wake_scheduler_unavailable".into(),
            reason_vi: "Phần cứng hỗ trợ S3 + RTC nhưng bộ hẹn giờ đánh thức tự động từ Ngủ sang Tắt máy chưa được bật. Hãy tắt Ngủ để dùng nhánh Bỏ qua Ngủ → Tắt máy trực tiếp.".into(),
        }
    } else {
        SleepToShutdownCapability {
            supported: true,
            code: "supported_s3_rtc".into(),
            reason_vi: "Hỗ trợ S3 + RTC Wake. Khi tỉnh dậy WattPulse vẫn kiểm tra lại an toàn và đếm ngược 120 giây trước khi tắt máy.".into(),
        }
    }
}

/// Pure check for recognized slideshow presentation window classes.
/// Generic borderless/F11 fullscreen non-game windows (e.g. Chrome/Opera F11 static page)
/// MUST return `false`, and any game MUST return `false`.
pub fn is_recognized_presentation_window_class(
    class_name: &str,
    app_key: &str,
    is_game: bool,
) -> bool {
    if is_game {
        return false;
    }
    let cls = class_name.trim();
    if cls.eq_ignore_ascii_case("screenClass") {
        return app_key.trim().eq_ignore_ascii_case("powerpnt");
    }
    if cls.eq_ignore_ascii_case("WppSlideShowWnd") {
        return app_key.trim().eq_ignore_ascii_case("wpp");
    }
    false
}

fn is_shell_or_service_root_stem(low_stem: &str) -> bool {
    matches!(
        low_stem,
        "explorer"
            | "svchost"
            | "services"
            | "wininit"
            | "winlogon"
            | "userinit"
            | "sihost"
            | "runtimebroker"
            | "applicationframehost"
            | "cmd"
            | "powershell"
            | "pwsh"
            | "windowsterminal"
            | "wt"
            | "conhost"
    )
}

fn exe_stem_low(exe_path: &str) -> String {
    let cleaned = exe_path.trim().trim_matches('"');
    let last = cleaned
        .rsplit(|c| c == '\\' || c == '/')
        .next()
        .unwrap_or(cleaned);
    let stem = if last.to_lowercase().ends_with(".exe") {
        &last[..last.len() - 4]
    } else {
        last
    };
    stem.trim().to_lowercase()
}

/// Resolves a PID through `parent_map` (up to 6 hops) and `exe_by_pid` to a canonical app identity,
/// rolling WebView2 subprocesses up to their owning application while stopping before
/// shell/terminal/service roots (`explorer.exe`, `powershell.exe`, `svchost.exe`, etc.).
pub fn resolve_pid_to_app(
    pid: u32,
    parent_map: &HashMap<u32, u32>,
    exe_by_pid: &HashMap<u32, String>,
) -> Option<CanonicalAppIdentity> {
    if pid == 0 {
        return None;
    }
    // A parent alone is insufficient. An unattributed or already exited PID
    // must not produce evidence for an app that happens to own its old parent.
    exe_by_pid.get(&pid)?;
    let first = canonicalize_app_identity(exe_by_pid.get(&pid)?, None, None)?;
    if first.app_key != "webview2-runtime" {
        return Some(first);
    }
    let mut cur = pid;
    for _ in 0..6 {
        let Some(&ppid) = parent_map.get(&cur) else {
            break;
        };
        if ppid == 0 || ppid == cur {
            break;
        }
        cur = ppid;
        let Some(exe_path) = exe_by_pid.get(&cur) else {
            break;
        };
        if is_shell_or_service_root_stem(&exe_stem_low(exe_path)) {
            break;
        }
        let Some(host) = canonicalize_app_identity(exe_path, None, None) else {
            break;
        };
        if host.app_key != "webview2-runtime" {
            return (host.app_key != "windows-system").then_some(host);
        }
    }
    None
}

/// Rolls per-PID `engtype_videodecode` GPU percentages up through `parent_map` + `exe_by_pid`
/// into per-`app_key` attributed decode percentages. Never fabricates or broadcasts global decode.
pub fn rollup_video_decode_by_app(
    gpu_video_decode_by_pid: &HashMap<u32, f64>,
    parent_map: &HashMap<u32, u32>,
    exe_by_pid: &HashMap<u32, String>,
) -> HashMap<String, f64> {
    let mut out: HashMap<String, f64> = HashMap::new();
    for (&pid, &pct) in gpu_video_decode_by_pid {
        if !pct.is_finite() || pct <= 0.01 {
            continue;
        }
        if let Some(canon) = resolve_pid_to_app(pid, parent_map, exe_by_pid) {
            let entry = out.entry(canon.app_key).or_insert(0.0);
            *entry = (*entry + pct).clamp(0.0, 100.0);
        }
    }
    out
}

// ============================================================================
// Windows Implementation
// ============================================================================

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use std::ffi::{c_void, OsString};
    use std::mem::{size_of, zeroed};
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicU8, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::Duration;

    use windows::core::{Interface, GUID, PWSTR};
    use windows::Foundation::{AsyncStatus, IAsyncOperation};
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus,
    };
    use windows::Media::MediaPlaybackType;
    use windows::Win32::Foundation::{
        CloseHandle, LocalFree, BOOL, HANDLE, HLOCAL, HWND, LPARAM, RECT, RPC_E_CHANGED_MODE,
    };
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
    use windows::Win32::Media::Audio::{
        eRender, AudioSessionStateActive, IAudioSessionControl2, IAudioSessionManager2,
        IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
    };
    use windows::Win32::System::Power::{
        CallNtPowerInformation, PowerClearRequest, PowerCreateRequest, PowerGetActiveScheme,
        PowerReadACValueIndex, PowerRequestDisplayRequired, PowerSetRequest,
        PowerSettingRegisterNotification, PowerSettingUnregisterNotification,
        PowerSystemSleeping3, SystemPowerCapabilities, DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS,
        HPOWERNOTIFY, POWERBROADCAST_SETTING, SYSTEM_POWER_CAPABILITIES,
    };
    use windows::Win32::System::SystemServices::{
        GUID_ALLOW_RTC_WAKE, GUID_CONSOLE_DISPLAY_STATE, GUID_SLEEP_SUBGROUP,
        POWER_REQUEST_CONTEXT_VERSION,
    };
    use windows::Win32::System::Threading::{
        POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
    };
    use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_PRESENTATION_MODE};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetWindowRect, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible, DEVICE_NOTIFY_CALLBACK, PBT_POWERSETTINGCHANGE,
    };

    use crate::app_catalog::{canonicalize_aumid, is_browser_key, is_video_player_key};

    const GSMTC_RETRY_COOLDOWN_MS: i64 = 30_000;
    const GSMTC_PENDING_TIMEOUT_MS: i64 = 10_000;

    pub fn probe_sleep_to_shutdown_capability() -> SleepToShutdownCapability {
        unsafe {
            let mut caps: SYSTEM_POWER_CAPABILITIES = zeroed();
            let status = CallNtPowerInformation(
                SystemPowerCapabilities,
                None,
                0,
                Some(&mut caps as *mut _ as *mut c_void),
                size_of::<SYSTEM_POWER_CAPABILITIES>() as u32,
            );
            if status.0 != 0 {
                return SleepToShutdownCapability {
                    supported: false,
                    code: "unsupported_platform".into(),
                    reason_vi: "Không đọc được cấu hình nguồn hệ thống để xác nhận Ngủ → Tắt máy. Hãy tắt Ngủ để dùng nhánh Bỏ qua Ngủ → Tắt máy trực tiếp.".into(),
                };
            }

            let aoac = caps.AoAc.as_bool();
            let system_s3 = caps.SystemS3.as_bool();
            let rtc_wake_supports_s3 = caps.RtcWake.0 >= PowerSystemSleeping3.0;

            if !aoac && system_s3 && rtc_wake_supports_s3 {
                // Also inspect Windows Power Plan "Allow Wake Timers" on AC if readable
                let mut scheme_ptr: *mut GUID = null_mut();
                if PowerGetActiveScheme(None, &mut scheme_ptr).is_ok() && !scheme_ptr.is_null() {
                    let mut ac_wake_idx = 1u32;
                    let read_err = PowerReadACValueIndex(
                        None,
                        Some(scheme_ptr as *const GUID),
                        Some(&GUID_SLEEP_SUBGROUP),
                        Some(&GUID_ALLOW_RTC_WAKE),
                        &mut ac_wake_idx,
                    );
                    let _ = LocalFree(HLOCAL(scheme_ptr as *mut c_void));
                    if read_err.0 == 0 && ac_wake_idx == 0 {
                        return SleepToShutdownCapability {
                            supported: false,
                            code: "unsupported_wake_timers_disabled".into(),
                            reason_vi: "Hẹn giờ đánh thức (Allow Wake Timers) đang tắt trong Windows Power Plan. Hãy tắt Ngủ để dùng nhánh Bỏ qua Ngủ → Tắt máy trực tiếp.".into(),
                        };
                    }
                }
            }

            // Pass `wake_scheduler_implemented = false` so WattPulse never claims Sleep -> Shutdown
            // is active unless a real S3 RTC wake-timer scheduler is armed on the host.
            classify_power_capabilities(aoac, system_s3, rtc_wake_supports_s3, false)
        }
    }

    unsafe extern "system" fn display_power_notify_cb(
        context: *const c_void,
        notify_type: u32,
        setting: *const c_void,
    ) -> u32 {
        if !context.is_null() && notify_type == PBT_POWERSETTINGCHANGE && !setting.is_null() {
            let pbs = &*(setting as *const POWERBROADCAST_SETTING);
            if pbs.PowerSetting == GUID_CONSOLE_DISPLAY_STATE && pbs.DataLength >= 4 {
                let raw_val = std::ptr::read_unaligned(pbs.Data.as_ptr() as *const u32);
                let state_u8 = raw_val.min(255) as u8;
                let atom = &*(context as *const AtomicU8);
                atom.store(state_u8, Ordering::Relaxed);
            }
        }
        0
    }

    pub struct DisplayStateWatcher {
        state: Arc<AtomicU8>,
        _params: Box<DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS>,
        handle: HPOWERNOTIFY,
    }

    // SAFETY: `state` is an `Arc<AtomicU8>` whose raw pointer inside `_params` remains valid
    // for the entire lifetime of `DisplayStateWatcher`, and `Drop` unregisters `handle`
    // (waiting for any in-flight OS callback) before `_params` and `state` are dropped.
    unsafe impl Send for DisplayStateWatcher {}
    unsafe impl Sync for DisplayStateWatcher {}

    impl Default for DisplayStateWatcher {
        fn default() -> Self {
            Self::new()
        }
    }

    impl DisplayStateWatcher {
        pub fn new() -> Self {
            let state = Arc::new(AtomicU8::new(u8::MAX));
            let state_ptr = Arc::as_ptr(&state) as *mut c_void;
            let mut params = Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
                Callback: Some(display_power_notify_cb),
                Context: state_ptr,
            });
            let mut reg_raw: *mut c_void = null_mut();
            let handle = unsafe {
                let err = PowerSettingRegisterNotification(
                    &GUID_CONSOLE_DISPLAY_STATE,
                    DEVICE_NOTIFY_CALLBACK,
                    HANDLE(&mut *params as *mut DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS as *mut c_void),
                    &mut reg_raw,
                );
                if err.0 == 0 && !reg_raw.is_null() {
                    HPOWERNOTIFY(reg_raw as isize)
                } else {
                    HPOWERNOTIFY(0)
                }
            };
            Self {
                state,
                _params: params,
                handle,
            }
        }

        pub fn is_display_off_confirmed(&self) -> bool {
            self.can_confirm_display_off() && is_console_display_off(self.state.load(Ordering::Relaxed))
        }

        pub fn can_confirm_display_off(&self) -> bool {
            !self.handle.is_invalid()
        }
    }

    impl Drop for DisplayStateWatcher {
        fn drop(&mut self) {
            if !self.handle.is_invalid() {
                unsafe {
                    let _ = PowerSettingUnregisterNotification(self.handle);
                }
                self.handle = HPOWERNOTIFY(0);
            }
        }
    }

    struct NativeDisplayRequestBackend {
        reason_utf16: Box<[u16]>,
    }

    impl DisplayRequestBackend<HANDLE> for NativeDisplayRequestBackend {
        fn create(&mut self) -> Result<HANDLE, i32> {
            let ctx = REASON_CONTEXT {
                Version: POWER_REQUEST_CONTEXT_VERSION,
                Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
                Reason: REASON_CONTEXT_0 {
                    SimpleReasonString: PWSTR(self.reason_utf16.as_ptr() as *mut u16),
                },
            };
            unsafe { PowerCreateRequest(&ctx).map_err(|e| e.code().0) }
        }
        fn set(&mut self, handle: HANDLE) -> Result<(), i32> {
            unsafe { PowerSetRequest(handle, PowerRequestDisplayRequired).map_err(|e| e.code().0) }
        }
        fn clear(&mut self, handle: HANDLE) -> Result<(), i32> {
            unsafe { PowerClearRequest(handle, PowerRequestDisplayRequired).map_err(|e| e.code().0) }
        }
        fn close(&mut self, handle: HANDLE) -> Result<(), i32> {
            unsafe { CloseHandle(handle).map_err(|e| e.code().0) }
        }
    }

    struct DisplayKeepAwakeRequest {
        lifecycle: DisplayRequestLifecycle<HANDLE>,
        backend: NativeDisplayRequestBackend,
    }

    // The private request handle is exclusively accessed under the mutex.
    unsafe impl Send for DisplayKeepAwakeRequest {}

    impl DisplayKeepAwakeRequest {
        fn new() -> Self {
            let wide: Vec<u16> =
                OsString::from("WattPulse đang giữ sáng màn hình theo quy tắc người dùng")
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect();
            Self {
                lifecycle: DisplayRequestLifecycle::new(),
                backend: NativeDisplayRequestBackend { reason_utf16: wide.into_boxed_slice() },
            }
        }

        fn set(&mut self, required: bool) -> DisplayRequestOutcome {
            self.lifecycle.sync(required, &mut self.backend)
        }
    }

    impl Drop for DisplayKeepAwakeRequest {
        fn drop(&mut self) {
            let _ = self.set(false);
        }
    }

    static KEEP_AWAKE_REQUEST: OnceLock<Mutex<DisplayKeepAwakeRequest>> = OnceLock::new();

    pub fn set_display_keep_awake_request(required: bool) -> DisplayRequestOutcome {
        if !required && KEEP_AWAKE_REQUEST.get().is_none() {
            return DisplayRequestOutcome::confirmed(false);
        }
        let lock = KEEP_AWAKE_REQUEST.get_or_init(|| Mutex::new(DisplayKeepAwakeRequest::new()));
        match lock.lock() {
            Ok(mut guard) => guard.set(required),
            Err(_) => DisplayRequestOutcome {
                active: None, retry: true, failure: Some(("lock", None)),
            },
        }
    }

    struct EnumWindowsCtx<'a> {
        parent_map: &'a HashMap<u32, u32>,
        exe_by_pid: &'a HashMap<u32, String>,
        live_game_keys: &'a HashSet<String>,
        visible_app_keys: HashSet<String>,
        presentation_app_keys: HashSet<String>,
        names_by_key: HashMap<String, String>,
    }

    unsafe extern "system" fn enum_visible_windows_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if lparam.0 == 0 {
            return BOOL(0);
        }
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return BOOL(1);
        }
        let mut cloaked: u32 = 0;
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            size_of::<u32>() as u32,
        )
        .is_err() || cloaked != 0
        {
            return BOOL(1);
        }
        let mut rect: RECT = zeroed();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return BOOL(1);
        }
        if (rect.right - rect.left) <= 40 || (rect.bottom - rect.top) <= 40 {
            return BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return BOOL(1);
        }

        let ctx = &mut *(lparam.0 as *mut EnumWindowsCtx<'_>);
        let Some(canon) = resolve_pid_to_app(pid, ctx.parent_map, ctx.exe_by_pid) else {
            return BOOL(1);
        };
        if canon.app_key == "windows-system" || canon.app_key == "explorer" {
            return BOOL(1);
        }

        let key_low = canon.app_key.to_lowercase();
        let is_game = canon.is_game || ctx.live_game_keys.contains(&key_low);
        ctx.visible_app_keys.insert(key_low.clone());
        ctx.names_by_key.entry(key_low.clone()).or_insert(canon.name);

        let mut cls_buf = [0u16; 128];
        let cls_len = GetClassNameW(hwnd, &mut cls_buf);
        if cls_len > 0 {
            let class_name = OsString::from_wide(&cls_buf[..cls_len as usize])
                .to_string_lossy()
                .into_owned();
            if is_recognized_presentation_window_class(&class_name, &key_low, is_game) {
                ctx.presentation_app_keys.insert(key_low);
            }
        }

        BOOL(1)
    }

    #[derive(Default)]
    struct WasapiAppAgg {
        name: String,
        any_unmuted: bool,
        max_unmuted_peak: f32,
        max_any_peak: f32,
    }

    impl WasapiAppAgg {
        fn signal(&self, within_debounce: bool) -> (bool, f32, bool) {
            if self.max_unmuted_peak > AUDIO_PEAK_THRESHOLD {
                return (true, self.max_unmuted_peak, false);
            }
            if self.max_any_peak > AUDIO_PEAK_THRESHOLD {
                // A playing session has signal, but its output is muted or unknown.
                return (true, self.max_any_peak, true);
            }
            if self.any_unmuted && within_debounce {
                return (true, 0.001, false);
            }
            (false, self.max_any_peak, !self.any_unmuted)
        }
    }

    #[test]
    fn a_muted_endpoint_preserves_playback_without_borrowing_audibility_from_a_silent_endpoint() {
        let mut app = WasapiAppAgg { max_any_peak: 0.5, ..Default::default() };
        assert_eq!(app.signal(true), (true, 0.5, true));
        app.any_unmuted = true;
        assert_eq!(app.signal(true), (true, 0.5, true));
        app.max_unmuted_peak = 0.05;
        assert_eq!(app.signal(false), (true, 0.05, false));
    }

    #[derive(Default)]
    struct GsmtcAppAgg {
        playing: bool,
        is_video: bool,
    }

    pub struct MediaActivityMonitor {
        last_audio_active_ms: HashMap<String, i64>,
        gsmtc_manager: Option<GlobalSystemMediaTransportControlsSessionManager>,
        pending_gsmtc_op:
            Option<(i64, IAsyncOperation<GlobalSystemMediaTransportControlsSessionManager>)>,
        last_gsmtc_attempt_ms: Option<i64>,
    }

    impl Default for MediaActivityMonitor {
        fn default() -> Self {
            Self::new()
        }
    }

    impl MediaActivityMonitor {
        pub fn new() -> Self {
            Self {
                last_audio_active_ms: HashMap::new(),
                gsmtc_manager: None,
                pending_gsmtc_op: None,
                last_gsmtc_attempt_ms: None,
            }
        }

        fn ensure_com_initialized() {
            unsafe {
                let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
                let _ = hr == RPC_E_CHANGED_MODE;
            }
        }

        fn poll_wasapi_sessions(
            &mut self,
            now_ms: i64,
            parent_map: &HashMap<u32, u32>,
            exe_by_pid: &HashMap<u32, String>,
        ) -> HashMap<String, (String, bool, f32, bool)> {
            let mut raw_agg: HashMap<String, WasapiAppAgg> = HashMap::new();

            unsafe {
                if let Ok(devices) = CoCreateInstance::<_, IMMDeviceEnumerator>(
                    &MMDeviceEnumerator,
                    None,
                    CLSCTX_ALL,
                ).and_then(|enumerator| enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)) {
                    for index in 0..devices.GetCount().unwrap_or(0) {
                        let Ok(device) = devices.Item(index) else {
                            continue;
                        };
                        let endpoint_unmuted = device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
                            .and_then(|volume| volume.GetMute())
                            .is_ok_and(|mute| !mute.as_bool());
                        let Ok(mgr) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)
                        else {
                            continue;
                        };
                        let Ok(sess_enum) = mgr.GetSessionEnumerator() else {
                            continue;
                        };
                        let count = sess_enum.GetCount().unwrap_or(0).clamp(0, 128);
                        for idx in 0..count {
                            let Ok(ctrl) = sess_enum.GetSession(idx) else {
                                continue;
                            };
                            let Ok(state) = ctrl.GetState() else {
                                continue;
                            };
                            if state != AudioSessionStateActive {
                                continue;
                            }
                            let Ok(ctrl2) = ctrl.cast::<IAudioSessionControl2>() else {
                                continue;
                            };
                            let pid = ctrl2.GetProcessId().unwrap_or(0);
                            if pid == 0 {
                                continue;
                            }
                            let Some(canon) = resolve_pid_to_app(pid, parent_map, exe_by_pid)
                            else {
                                continue;
                            };
                            if canon.app_key == "windows-system" {
                                continue;
                            }

                            let session_unmuted = ctrl
                                .cast::<ISimpleAudioVolume>()
                                .ok()
                                .and_then(|v| v.GetMute().ok())
                                .is_some_and(|mute| !mute.as_bool());
                            let peak_raw = ctrl
                                .cast::<IAudioMeterInformation>()
                                .ok()
                                .and_then(|m| m.GetPeakValue().ok())
                                .unwrap_or(0.0);
                            let peak = if peak_raw.is_finite() {
                                peak_raw.clamp(0.0, 1.0)
                            } else {
                                0.0
                            };

                            let key_low = canon.app_key.to_lowercase();
                            let entry = raw_agg.entry(key_low).or_insert_with(|| WasapiAppAgg {
                                name: canon.name,
                                any_unmuted: false,
                                max_unmuted_peak: 0.0,
                                max_any_peak: 0.0,
                            });
                            entry.max_any_peak = entry.max_any_peak.max(peak);
                            if endpoint_unmuted && session_unmuted {
                                entry.any_unmuted = true;
                                entry.max_unmuted_peak = entry.max_unmuted_peak.max(peak);
                            }
                        }
                    }
                }
            }

            let mut resolved: HashMap<String, (String, bool, f32, bool)> = HashMap::new();
            for (key, agg) in raw_agg {
                if agg.max_unmuted_peak > AUDIO_PEAK_THRESHOLD {
                    self.last_audio_active_ms.insert(key.clone(), now_ms);
                } else if !agg.any_unmuted || agg.max_any_peak > AUDIO_PEAK_THRESHOLD {
                    self.last_audio_active_ms.remove(&key);
                }
                let within_debounce = self
                    .last_audio_active_ms
                    .get(&key)
                    .map(|&last| now_ms >= last && now_ms - last <= AUDIO_DEBOUNCE_MS)
                    .unwrap_or(false);
                let (audio_active, reported_peak, muted) = agg.signal(within_debounce);
                resolved.insert(key, (agg.name, audio_active, reported_peak, muted));
            }

            // Also retain debounced apps whose active WASAPI session briefly disappeared between tracks (<4.5s)
            for (key, &last_seen) in &self.last_audio_active_ms {
                if !resolved.contains_key(key)
                    && now_ms >= last_seen
                    && now_ms - last_seen <= AUDIO_DEBOUNCE_MS
                {
                    let fallback_name = canonicalize_app_identity(key, None, None)
                        .map(|c| c.name)
                        .unwrap_or_else(|| key.clone());
                    resolved.insert(key.clone(), (fallback_name, true, 0.001, false));
                }
            }

            resolved
        }

        fn ensure_gsmtc_manager(
            &mut self,
            now_ms: i64,
        ) -> Option<&GlobalSystemMediaTransportControlsSessionManager> {
            if self.gsmtc_manager.is_some() {
                return self.gsmtc_manager.as_ref();
            }

            if let Some((started_ms, op)) = self.pending_gsmtc_op.take() {
                match op.Status() {
                    Ok(AsyncStatus::Completed) => {
                        if let Ok(mgr) = op.GetResults() {
                            self.gsmtc_manager = Some(mgr);
                            return self.gsmtc_manager.as_ref();
                        }
                    }
                    Ok(AsyncStatus::Started) if now_ms - started_ms < GSMTC_PENDING_TIMEOUT_MS => {
                        self.pending_gsmtc_op = Some((started_ms, op));
                        return None;
                    }
                    _ => {
                        let _ = op.Cancel();
                    }
                }
            }

            let cooldown_elapsed = self
                .last_gsmtc_attempt_ms
                .map(|last| now_ms - last >= GSMTC_RETRY_COOLDOWN_MS)
                .unwrap_or(true);
            if !cooldown_elapsed {
                return None;
            }

            self.last_gsmtc_attempt_ms = Some(now_ms);
            if let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() {
                // Bounded short check (<= 80 ms on initial lazy request only) so telemetry never stalls
                for _ in 0..8 {
                    match op.Status() {
                        Ok(AsyncStatus::Completed) => {
                            if let Ok(mgr) = op.GetResults() {
                                self.gsmtc_manager = Some(mgr);
                            }
                            return self.gsmtc_manager.as_ref();
                        }
                        Ok(AsyncStatus::Started) => {
                            std::thread::sleep(Duration::from_millis(10));
                        }
                        _ => return None,
                    }
                }
                self.pending_gsmtc_op = Some((now_ms, op));
            }

            self.gsmtc_manager.as_ref()
        }

        fn poll_gsmtc_sessions(&mut self, now_ms: i64) -> HashMap<String, GsmtcAppAgg> {
            let mut out: HashMap<String, GsmtcAppAgg> = HashMap::new();
            let Some(mgr) = self.ensure_gsmtc_manager(now_ms) else {
                return out;
            };

            let sessions = match mgr.GetSessions() {
                Ok(s) => s,
                Err(_) => {
                    self.gsmtc_manager = None;
                    return out;
                }
            };

            let count = sessions.Size().unwrap_or(0).min(64);
            for idx in 0..count {
                let Ok(session) = sessions.GetAt(idx) else {
                    continue;
                };
                let Ok(aumid_hstr) = session.SourceAppUserModelId() else {
                    continue;
                };
                let aumid_str = aumid_hstr.to_string_lossy();
                let Some(app_key) = canonicalize_aumid(&aumid_str) else {
                    continue;
                };
                let Ok(info) = session.GetPlaybackInfo() else {
                    continue;
                };
                let is_playing = info
                    .PlaybackStatus()
                    .map(|s| s == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
                    .unwrap_or(false);
                let is_video = info
                    .PlaybackType()
                    .ok()
                    .and_then(|iref| iref.Value().ok())
                    .map(|pt| pt == MediaPlaybackType::Video)
                    .unwrap_or(false);

                let entry = out.entry(app_key.to_lowercase()).or_default();
                entry.playing |= is_playing;
                entry.is_video |= is_playing && is_video;
            }
            out
        }

        pub fn sample(
            &mut self,
            now_ms: i64,
            fg_app_key: &str,
            apps: &[AppLiveMetric],
            parent_map: &HashMap<u32, u32>,
            exe_by_pid: &HashMap<u32, String>,
            gpu_video_decode_by_pid: &HashMap<u32, f64>,
        ) -> (Vec<AppMediaActivitySample>, bool) {
            Self::ensure_com_initialized();

            let mut live_game_keys: HashSet<String> = HashSet::new();
            let mut app_names: HashMap<String, String> = HashMap::new();
            for app in apps {
                let k = app.app_key.to_lowercase();
                if !app.name.trim().is_empty() {
                    app_names.insert(k.clone(), app.name.clone());
                }
                let cat_is_game = app.category.as_deref() == Some("game")
                    || canonicalize_app_identity(&app.app_key, Some(&app.name), Some(&app.exe_name))
                        .map(|c| c.is_game)
                        .unwrap_or(false);
                if cat_is_game {
                    live_game_keys.insert(k);
                }
            }

            // 1. EnumWindows for visible non-minimized windows + recognized slideshow classes
            let mut win_ctx = EnumWindowsCtx {
                parent_map,
                exe_by_pid,
                live_game_keys: &live_game_keys,
                visible_app_keys: HashSet::new(),
                presentation_app_keys: HashSet::new(),
                names_by_key: HashMap::new(),
            };
            unsafe {
                let _ = EnumWindows(
                    Some(enum_visible_windows_cb),
                    LPARAM(&mut win_ctx as *mut EnumWindowsCtx<'_> as isize),
                );
            }
            for (k, v) in win_ctx.names_by_key {
                app_names.entry(k).or_insert(v);
            }

            // 2. Windows Shell presentation notification state (strictly QUNS_PRESENTATION_MODE,
            // NEVER QUNS_RUNNING_D3D_FULL_SCREEN!)
            let shell_presentation_mode = unsafe {
                matches!(
                    SHQueryUserNotificationState(),
                    Ok(s) if s == QUNS_PRESENTATION_MODE
                )
            };

            // QUNS is system-wide. Only report it alongside a presentation window
            // owned by this app; it cannot identify a slideshow on its own.
            let presentation_mode_active = shell_presentation_mode
                && win_ctx.presentation_app_keys.contains(&fg_app_key.trim().to_lowercase());

            // 3. WASAPI per-app audio sessions with 4.5s debounce
            let wasapi_map = self.poll_wasapi_sessions(now_ms, parent_map, exe_by_pid);

            // 4. WinRT GSMTC session playback status + type (no titles/artists/thumbnails!)
            let gsmtc_map = self.poll_gsmtc_sessions(now_ms);

            // 5. Strict per-PID GPU video decode rollup (DOT Invariant #1: NEVER use global decode!)
            let decode_by_app =
                rollup_video_decode_by_app(gpu_video_decode_by_pid, parent_map, exe_by_pid);

            // 6. Merge observed keys
            let mut all_keys: HashSet<String> = HashSet::new();
            for k in wasapi_map.keys() {
                all_keys.insert(k.clone());
            }
            for k in gsmtc_map.keys() {
                all_keys.insert(k.clone());
            }
            for k in &win_ctx.presentation_app_keys {
                all_keys.insert(k.clone());
            }
            for k in decode_by_app.keys() {
                all_keys.insert(k.clone());
            }
            // Include visible browsers & video players for diagnostic visibility (with 0% unattributed decode if idle)
            for app in apps {
                let k = app.app_key.to_lowercase();
                if win_ctx.visible_app_keys.contains(&k)
                    && (is_browser_key(&k) || is_video_player_key(&k))
                {
                    all_keys.insert(k);
                }
            }

            let mut samples: Vec<AppMediaActivitySample> = Vec::with_capacity(all_keys.len());
            for key in all_keys {
                let is_game = live_game_keys.contains(&key)
                    || canonicalize_app_identity(&key, None, None)
                        .map(|c| c.is_game)
                        .unwrap_or(false);
                let (wasapi_name, audio_active, audio_peak, audio_muted) = wasapi_map
                    .get(&key)
                    .cloned()
                    .unwrap_or_else(|| (String::new(), false, 0.0, false));
                let gsmtc = gsmtc_map.get(&key);
                let gsmtc_playing = gsmtc.map(|g| g.playing).unwrap_or(false);
                let gsmtc_is_video = gsmtc.map(|g| g.is_video).unwrap_or(false);

                let (video_decode_pct, video_decode_attributed) =
                    if let Some(&pct) = decode_by_app.get(&key) {
                        (pct, true)
                    } else {
                        (0.0, false)
                    };

                let name = app_names
                    .get(&key)
                    .cloned()
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| (!wasapi_name.trim().is_empty()).then_some(wasapi_name))
                    .or_else(|| canonicalize_app_identity(&key, None, None).map(|c| c.name))
                    .unwrap_or_else(|| key.clone());

                samples.push(AppMediaActivitySample {
                    app_key: key.clone(),
                    name,
                    audio_active,
                    audio_peak,
                    audio_muted,
                    gsmtc_playing,
                    gsmtc_is_video,
                    window_visible: win_ctx.visible_app_keys.contains(&key),
                    is_presentation_window: !is_game && win_ctx.presentation_app_keys.contains(&key),
                    video_decode_pct,
                    video_decode_attributed,
                });
            }

            // 7. Prune stale audio debounce timestamps older than 60s
            self.last_audio_active_ms
                .retain(|_, &mut last_ts| now_ms.saturating_sub(last_ts) <= AUDIO_HISTORY_PRUNE_MS);

            // 8. Deterministic sort by app_key
            samples.sort_by(|a, b| a.app_key.cmp(&b.app_key));

            (samples, presentation_mode_active)
        }
    }
}

// ============================================================================
// Non-Windows Stubs (Linux & macOS)
// ============================================================================

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::*;

    pub fn probe_sleep_to_shutdown_capability() -> SleepToShutdownCapability {
        unavailable_display_confirmation()
    }

    #[derive(Default)]
    pub struct DisplayStateWatcher;

    impl DisplayStateWatcher {
        pub fn new() -> Self {
            Self
        }

        pub fn is_display_off_confirmed(&self) -> bool {
            false
        }
    }

    pub fn set_display_keep_awake_request(required: bool) -> DisplayRequestOutcome {
        DisplayRequestOutcome::unsupported(required)
    }

    #[derive(Default)]
    pub struct MediaActivityMonitor;

    impl MediaActivityMonitor {
        pub fn new() -> Self {
            Self
        }

        pub fn sample(
            &mut self,
            _now_ms: i64,
            _fg_app_key: &str,
            _apps: &[AppLiveMetric],
            _parent_map: &HashMap<u32, u32>,
            _exe_by_pid: &HashMap<u32, String>,
            _gpu_video_decode_by_pid: &HashMap<u32, f64>,
        ) -> (Vec<AppMediaActivitySample>, bool) {
            (Vec::new(), false)
        }
    }
}

pub use imp::{
    probe_sleep_to_shutdown_capability, set_display_keep_awake_request, DisplayStateWatcher,
    MediaActivityMonitor,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct FakeDisplayBackend {
        calls: Vec<&'static str>,
        fail_create: bool,
        fail_set: bool,
        fail_clear: bool,
        fail_close: bool,
        handle_open: bool,
        count: u8,
    }

    impl DisplayRequestBackend<u8> for FakeDisplayBackend {
        fn create(&mut self) -> Result<u8, i32> {
            self.calls.push("create");
            if self.fail_create { return Err(1); }
            assert!(!self.handle_open, "never leak or duplicate a handle");
            self.handle_open = true;
            Ok(1)
        }
        fn set(&mut self, _handle: u8) -> Result<(), i32> {
            self.calls.push("set");
            assert!(self.handle_open);
            assert_eq!(self.count, 0, "never increment an existing request");
            if self.fail_set { return Err(2); }
            self.count = 1;
            Ok(())
        }
        fn clear(&mut self, _handle: u8) -> Result<(), i32> {
            self.calls.push("clear");
            assert!(self.handle_open);
            assert_eq!(self.count, 1, "never clear an unset request");
            if self.fail_clear { return Err(3); }
            self.count = 0;
            Ok(())
        }
        fn close(&mut self, _handle: u8) -> Result<(), i32> {
            self.calls.push("close");
            assert!(self.handle_open);
            if self.fail_close { return Err(4); }
            self.handle_open = false;
            self.count = 0;
            Ok(())
        }
    }

    #[test]
    fn display_request_create_and_set_failures_are_retryable_without_duplicates() {
        let mut request = DisplayRequestLifecycle::new();
        let mut backend = FakeDisplayBackend { fail_create: true, ..Default::default() };
        let failed = request.sync(true, &mut backend);
        assert_eq!(failed.active, Some(false));
        assert!(failed.retry);
        assert_eq!(failed.failure, Some(("create", Some(1))));
        backend.fail_create = false;
        backend.fail_set = true;
        let failed = request.sync(true, &mut backend);
        assert_eq!(failed.active, Some(false));
        assert!(failed.retry);
        assert_eq!(failed.failure, Some(("set", Some(2))));
        backend.fail_set = false;
        assert_eq!(request.sync(true, &mut backend), DisplayRequestOutcome::confirmed(true));
        assert_eq!(request.sync(true, &mut backend), DisplayRequestOutcome::confirmed(true));
        assert_eq!(backend.calls, ["create", "create", "set", "set"]);
        assert_eq!(request.sync(false, &mut backend), DisplayRequestOutcome::confirmed(false));
        assert_eq!(request.sync(false, &mut backend), DisplayRequestOutcome::confirmed(false));
        assert_eq!(backend.calls, ["create", "create", "set", "set", "clear", "close"]);
        assert!(!backend.handle_open);
    }

    #[test]
    fn display_request_clear_failure_uses_close_and_reports_warning() {
        let mut request = DisplayRequestLifecycle::new();
        let mut backend = FakeDisplayBackend::default();
        request.sync(true, &mut backend);
        backend.fail_clear = true;
        let outcome = request.sync(false, &mut backend);
        assert_eq!(outcome.active, Some(false));
        assert!(!outcome.retry);
        assert_eq!(outcome.failure, Some(("clear", Some(3))));
        assert!(!backend.handle_open);
        backend.fail_clear = false;
        assert_eq!(request.sync(true, &mut backend), DisplayRequestOutcome::confirmed(true));
        assert_eq!(backend.calls, ["create", "set", "clear", "close", "create", "set"]);
    }

    #[test]
    fn display_request_failed_clear_and_close_never_reacquire_uncertain_handle() {
        let mut request = DisplayRequestLifecycle::new();
        let mut backend = FakeDisplayBackend::default();
        request.sync(true, &mut backend);
        backend.fail_clear = true;
        backend.fail_close = true;
        let outcome = request.sync(false, &mut backend);
        assert_eq!(outcome.active, None);
        assert!(outcome.retry);
        let retry = request.sync(true, &mut backend);
        assert_eq!(retry.active, None);
        assert!(retry.retry);
        assert_eq!(backend.calls, ["create", "set", "clear", "close", "clear", "close"]);
        backend.fail_clear = false;
        backend.fail_close = false;
        let cleanup = request.sync(true, &mut backend);
        assert_eq!(cleanup.active, Some(false));
        assert!(cleanup.retry);
        assert!(!backend.handle_open);
        assert_eq!(request.sync(true, &mut backend), DisplayRequestOutcome::confirmed(true));
        assert_eq!(backend.calls, ["create", "set", "clear", "close", "clear", "close", "clear", "close", "create", "set"]);
    }

    #[test]
    fn display_request_failed_set_cleanup_and_failed_close_retry_without_clear() {
        let mut request = DisplayRequestLifecycle::new();
        let mut backend = FakeDisplayBackend { fail_set: true, fail_close: true, ..Default::default() };
        request.sync(true, &mut backend);
        let outcome = request.sync(false, &mut backend);
        assert_eq!(outcome.active, Some(false));
        assert!(outcome.retry);
        backend.fail_close = false;
        assert_eq!(request.sync(false, &mut backend), DisplayRequestOutcome::confirmed(false));
        assert_eq!(backend.calls, ["create", "set", "close", "close"]);
        assert!(!backend.handle_open);
    }

    #[test]
    fn display_request_true_intent_after_successful_clear_and_failed_close_recreates() {
        let mut request = DisplayRequestLifecycle::new();
        let mut backend = FakeDisplayBackend::default();
        request.sync(true, &mut backend);
        backend.fail_close = true;
        assert!(request.sync(false, &mut backend).retry);
        let blocked = request.sync(true, &mut backend);
        assert_eq!(blocked.active, Some(false));
        assert!(blocked.retry);
        assert_eq!(backend.calls, ["create", "set", "clear", "close", "close"]);
        backend.fail_close = false;
        let cleaned = request.sync(true, &mut backend);
        assert_eq!(cleaned.active, Some(false));
        assert!(cleaned.retry);
        assert!(!backend.handle_open);
        assert_eq!(request.sync(true, &mut backend), DisplayRequestOutcome::confirmed(true));
        assert_eq!(backend.calls, ["create", "set", "clear", "close", "close", "close", "create", "set"]);
    }

    #[test]
    fn display_request_true_intent_after_failed_set_and_failed_close_recreates() {
        let mut request = DisplayRequestLifecycle::new();
        let mut backend = FakeDisplayBackend { fail_set: true, fail_close: true, ..Default::default() };
        assert!(request.sync(true, &mut backend).retry);
        assert!(request.sync(false, &mut backend).retry);
        backend.fail_set = false;
        let blocked = request.sync(true, &mut backend);
        assert_eq!(blocked.active, Some(false));
        assert!(blocked.retry);
        assert_eq!(backend.calls, ["create", "set", "close", "close"]);
        backend.fail_close = false;
        assert!(request.sync(true, &mut backend).retry);
        assert!(!backend.handle_open);
        assert_eq!(request.sync(true, &mut backend), DisplayRequestOutcome::confirmed(true));
        assert_eq!(backend.calls, ["create", "set", "close", "close", "close", "create", "set"]);
    }

    #[test]
    fn display_request_successful_clear_is_not_repeated_on_failed_close() {
        let mut request = DisplayRequestLifecycle::new();
        let mut backend = FakeDisplayBackend::default();
        request.sync(true, &mut backend);
        backend.fail_close = true;
        let outcome = request.sync(false, &mut backend);
        assert_eq!(outcome.active, Some(false));
        assert!(outcome.retry);
        backend.fail_close = false;
        assert_eq!(request.sync(false, &mut backend), DisplayRequestOutcome::confirmed(false));
        assert_eq!(backend.calls, ["create", "set", "clear", "close", "close"]);
    }


    #[test]
    fn classify_power_capabilities_never_claims_s3_wake_without_implemented_scheduler() {
        let s0ix = classify_power_capabilities(true, false, false, false);
        assert!(!s0ix.supported);
        assert_eq!(s0ix.code, "unsupported_modern_standby_s0ix");

        let no_s3 = classify_power_capabilities(false, false, true, false);
        assert!(!no_s3.supported);
        assert_eq!(no_s3.code, "unsupported_no_s3");

        let no_rtc = classify_power_capabilities(false, true, false, false);
        assert!(!no_rtc.supported);
        assert_eq!(no_rtc.code, "unsupported_no_rtc_wake");

        // DOT Invariant #3: S3 + !AoAc + RtcWake with wake_scheduler_implemented == false MUST be unsupported
        let unscheduled = classify_power_capabilities(false, true, true, false);
        assert!(!unscheduled.supported);
        assert_eq!(unscheduled.code, "unsupported_wake_scheduler_unavailable");

        let full = classify_power_capabilities(false, true, true, true);
        assert!(full.supported);
        assert_eq!(full.code, "supported_s3_rtc");
    }

    #[test]
    fn presentation_window_classifier_accepts_only_slideshow_classes_and_rejects_f11_browsers_and_games() {
        // PowerPoint & WPS slideshow windows
        assert!(is_recognized_presentation_window_class(
            "screenClass",
            "powerpnt",
            false
        ));
        assert!(is_recognized_presentation_window_class(
            "SCREENCLASS",
            "powerpnt",
            false
        ));
        assert!(is_recognized_presentation_window_class(
            "WppSlideShowWnd",
            "wpp",
            false
        ));

        // LibreOffice shares SALFRAME with ordinary document windows.
        assert!(!is_recognized_presentation_window_class(
            "SALFRAME",
            "soffice",
            false
        ));

        // Generic F11 fullscreen browser (Chrome / Opera GX) MUST NOT be treated as presentation
        assert!(!is_recognized_presentation_window_class(
            "Chrome_WidgetWin_1",
            "opera",
            false
        ));
        assert!(!is_recognized_presentation_window_class(
            "Chrome_WidgetWin_1",
            "chrome",
            false
        ));

        // Games MUST NEVER be treated as presentation even if class collided
        assert!(!is_recognized_presentation_window_class(
            "screenClass",
            "black-myth-wukong",
            true
        ));
    }

    #[test]
    fn resolves_audio_and_gpu_subprocesses_to_host_app_without_leaking_to_explorer_or_unrelated_apps() {
        let mut parents = HashMap::new();
        let mut exes = HashMap::new();

        // Explorer (100) -> Opera GX root (1000) -> Opera GPU/Audio utility child (1050)
        exes.insert(100, r"C:\Windows\explorer.exe".into());
        exes.insert(
            1000,
            r"C:\Users\Admin\AppData\Local\Programs\Opera GX\opera.exe".into(),
        );
        exes.insert(
            1050,
            r"C:\Users\Admin\AppData\Local\Programs\Opera GX\opera.exe".into(),
        );
        parents.insert(1000, 100);
        parents.insert(1050, 1000);

        // Explorer (100) -> VLC (2000)
        exes.insert(2000, r"C:\Program Files\VideoLAN\VLC\vlc.exe".into());
        parents.insert(2000, 100);

        // Host app Spotify (3000) -> WebView2 / helper child (3010)
        exes.insert(
            3000,
            r"C:\Users\Admin\AppData\Roaming\Spotify\Spotify.exe".into(),
        );
        exes.insert(
            3010,
            r"C:\Program Files (x86)\Microsoft\EdgeWebView\Application\msedgewebview2.exe".into(),
        );
        parents.insert(3000, 100);
        parents.insert(3010, 3000);

        assert_eq!(
            resolve_pid_to_app(1050, &parents, &exes)
                .map(|c| c.app_key)
                .as_deref(),
            Some("opera")
        );
        assert_eq!(
            resolve_pid_to_app(2000, &parents, &exes)
                .map(|c| c.app_key)
                .as_deref(),
            Some("vlc")
        );
        assert_eq!(
            resolve_pid_to_app(3010, &parents, &exes)
                .map(|c| c.app_key)
                .as_deref(),
            Some("spotify")
        );

        // Per-PID GPU video decode: VLC decoding at 28% attributes ONLY to `vlc`, never to `opera`
        let mut decode_pids = HashMap::new();
        decode_pids.insert(2000, 28.4);
        let rolled = rollup_video_decode_by_app(&decode_pids, &parents, &exes);
        assert_eq!(rolled.get("vlc").copied(), Some(28.4));
        assert!(!rolled.contains_key("opera"));
    }
}

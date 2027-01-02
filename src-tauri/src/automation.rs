use chrono::{Datelike, Local};
use std::collections::{HashMap, HashSet};
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
use std::process::Command;

use crate::app_catalog::{canonicalize_app_identity, is_app_protected};
use crate::sleep_shutdown::{Cancel as TimerCancel, DispatchResult, Progress as TimerProgress, StartResult, GRACE_SEC};
use crate::types::{SleepShutdownTimerStatus, StageProfileConfig};
use crate::savings::{
    classify_workload_bucket, evaluate_tick_savings, observe_baseline_sample, observe_setup_sample,
    workload_bucket_label, MitigatedAppDeltaInput, SavingsEvalInput, TelemetryPoint,
    TickSavingsEvaluation,
};
use crate::tariff::{
    compute_budget_progress, days_in_month, estimate_monthly_vnd_for_watts, resolve_mode_target_hz,
};
use crate::idle_policy::{IdleAction, IdlePolicyEngine, NONFORCED_SHUTDOWN_COMMAND_PREVIEW};
use crate::types::{
    ActiveAlertItem, AppSettings, AutomationLiveState, AutomationLogItem, BaselineProfileState,
    BudgetProgressSummary, CalibrationRecord, DetectedWasteApp, IdleAutomationLiveStatus, IdleAutomationPolicy,
    LiveSnapshot, RawSensorTick,
};

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[allow(dead_code)]
pub struct ModeMeta {
    pub name: &'static str,
    pub windows_plan: &'static str,
    pub windows_plan_label: &'static str,
    pub vampire_threshold_w: Option<f64>,
    pub afk_monitor_off_min: Option<u64>,
    pub afk_sleep_min: Option<u64>,
    pub notify_repeat_warning_min: u32,
    pub notify_repeat_critical_min: u32,
}

pub fn get_mode_meta(mode: &str) -> ModeMeta {
    match mode {
        "freedom" => ModeMeta {
            name: "Tự do",
            windows_plan: "high",
            windows_plan_label: "High Performance",
            vampire_threshold_w: None,
            afk_monitor_off_min: None,
            afk_sleep_min: None,
            notify_repeat_warning_min: 30,
            notify_repeat_critical_min: 30,
        },
        "eco" => ModeMeta {
            name: "Tiết kiệm",
            windows_plan: "saver",
            windows_plan_label: "Power Saver",
            vampire_threshold_w: Some(12.0),
            afk_monitor_off_min: Some(5),
            afk_sleep_min: None,
            notify_repeat_warning_min: 20,
            notify_repeat_critical_min: 15,
        },
        "ultra" => ModeMeta {
            name: "Siêu tiết kiệm",
            windows_plan: "saver",
            windows_plan_label: "Power Saver",
            vampire_threshold_w: Some(8.0),
            afk_monitor_off_min: Some(3),
            afk_sleep_min: Some(20),
            notify_repeat_warning_min: 15,
            notify_repeat_critical_min: 10,
        },
        _ => ModeMeta {
            name: "Cân bằng",
            windows_plan: "balanced",
            windows_plan_label: "Balanced",
            vampire_threshold_w: Some(18.0),
            afk_monitor_off_min: Some(15),
            afk_sleep_min: None,
            notify_repeat_warning_min: 30,
            notify_repeat_critical_min: 30,
        },
    }
}

pub fn get_alert_reminder_interval_min(mode: &str, severity: &str) -> u32 {
    let m = get_mode_meta(mode);
    if severity == "critical" {
        m.notify_repeat_critical_min
    } else {
        m.notify_repeat_warning_min
    }
}

const BOOST_TRIGGER_SUSTAIN_MS: i64 = 5_000;
const BOOST_EXIT_PROCESS_GONE_MS: i64 = 4_000;
const BOOST_EXIT_STILL_RUNNING_MS: i64 = 15_000;
const BOOST_REARM_COOLDOWN_MS: i64 = 15_000;

fn is_known_game_metric(app: &crate::types::AppLiveMetric) -> bool {
    app.category.as_deref() == Some("game")
        || canonicalize_app_identity(&app.app_key, Some(&app.name), Some(&app.exe_name))
            .map(|c| c.is_game)
            .unwrap_or(false)
}

fn resolve_boost_app_key(raw: &RawSensorTick, reason: &str) -> Option<String> {
    if reason.starts_with("Game") {
        if let Some(game) = raw
            .apps
            .iter()
            .filter(|a| is_known_game_metric(a))
            .max_by(|a, b| {
                let score = |x: &crate::types::AppLiveMetric| {
                    (if x.is_foreground { 1000.0 } else { 0.0 }) + x.gpu_pct * 5.0 + x.watts
                };
                score(a)
                    .partial_cmp(&score(b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        {
            if !game.app_key.trim().is_empty() {
                return Some(game.app_key.to_lowercase());
            }
        }
    } else if reason.starts_with("Render") {
        if let Some(render) = raw
            .apps
            .iter()
            .filter(|a| {
                canonicalize_app_identity(&a.app_key, Some(&a.name), Some(&a.exe_name))
                    .map(|c| c.is_render_creative)
                    .unwrap_or(false)
            })
            .max_by(|a, b| {
                let score = |x: &crate::types::AppLiveMetric| {
                    (if x.is_foreground { 1000.0 } else { 0.0 }) + x.watts + x.cpu_pct + x.gpu_pct
                };
                score(a)
                    .partial_cmp(&score(b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        {
            if !render.app_key.trim().is_empty() {
                return Some(render.app_key.to_lowercase());
            }
        }
    }

    let fg = raw.foreground_app_key.trim();
    if !fg.is_empty() {
        return Some(fg.to_lowercase());
    }
    raw.apps
        .iter()
        .find(|a| a.is_foreground && !a.app_key.trim().is_empty())
        .map(|a| a.app_key.to_lowercase())
}

fn is_boost_trigger_process_alive(
    raw: &RawSensorTick,
    tracked_app_key: Option<&str>,
    reason: Option<&str>,
) -> bool {
    if let Some(key) = tracked_app_key {
        if raw.foreground_app_key.eq_ignore_ascii_case(key)
            || raw.apps.iter().any(|a| a.app_key.eq_ignore_ascii_case(key))
        {
            return true;
        }
    }
    if reason.is_some_and(|r| r.starts_with("Game")) {
        return raw.apps.iter().any(is_known_game_metric);
    }
    false
}

/// Evaluates whether Smart Auto-Boost should hold native Max Hz & High Perf right now
/// for Games, Render/Creative apps, Fullscreen Video, or Custom Pinned Apps.
pub fn detect_auto_boost_reason(raw: &RawSensorTick, settings: &AppSettings) -> Option<String> {
    let pa = &settings.power_automation;
    if !pa.auto_game_boost || pa.active_mode == "freedom" {
        return None;
    }

    let fg_key = raw.foreground_app_key.to_lowercase();
    let fg_canon = canonicalize_app_identity(&fg_key, None, None);

    // 1. User's custom pinned boost apps
    if !fg_key.is_empty()
        && pa
            .custom_boost_app_keys
            .iter()
            .any(|k| k.eq_ignore_ascii_case(&fg_key))
    {
        return Some("App ưu tiên".into());
    }

    // 2. Games (known or dynamically detected Unity/Unreal/custom-engine game running/foreground)
    let any_known_game_running = raw.apps.iter().any(|a| {
        let is_game = a.category.as_deref() == Some("game")
            || canonicalize_app_identity(&a.app_key, Some(&a.name), Some(&a.exe_name))
                .map(|c| c.is_game)
                .unwrap_or(false);
        is_game && (a.is_foreground || a.gpu_pct >= 8.0 || a.watts >= 15.0)
    });
    if any_known_game_running {
        return Some("Game".into());
    }
    if let Some(ref c) = fg_canon {
        if c.is_game && (raw.gpu_util_pct >= 12.0 || raw.gpu_watts >= 25.0 || raw.is_fullscreen_app) {
            return Some("Game".into());
        }
    }
    if (raw.is_fullscreen_app && (raw.gpu_watts >= 45.0 || raw.gpu_util_pct >= 35.0))
        || (raw.gpu_util_pct >= 62.0 && raw.gpu_watts >= 65.0 && raw.user_active)
    {
        return Some("Game / 3D".into());
    }

    // 3. Render / Video Editing / 3D Creation
    // Never trigger solely on generic CPU% spikes (compilers, browser tabs, antivirus) which would blink DisplayPort Hz!
    if pa.auto_boost_render {
        let fg_render = fg_canon.as_ref().map(|c| c.is_render_creative).unwrap_or(false);
        let any_active_render = raw.apps.iter().any(|a| {
            canonicalize_app_identity(&a.app_key, Some(&a.name), Some(&a.exe_name))
                .map(|c| c.is_render_creative)
                .unwrap_or(false)
                && (a.is_foreground || a.cpu_pct >= 12.0 || a.gpu_pct >= 12.0 || a.watts >= 15.0)
        });
        if fg_render || any_active_render || raw.gpu_video_encode_pct >= 25.0 {
            return Some("Render / Sáng tạo".into());
        }
    }

    // 4. Fullscreen Video playback (Media Player or Fullscreen Browser decoding video)
    if pa.auto_boost_video {
        if let Some(ref c) = fg_canon {
            if c.is_video_player && (raw.is_fullscreen_app || raw.gpu_video_decode_pct >= 5.0) {
                return Some("Video".into());
            }
            if c.is_browser && raw.is_fullscreen_app && raw.gpu_video_decode_pct >= 10.0 {
                return Some("Video toàn màn hình".into());
            }
        }
    }

    None
}

struct WasteEntry {
    first_seen_ts: i64,
    last_seen_ts: i64,
    last_watts: f64,
    name: String,
    exe_name: String,
    icon_base64: Option<String>,
}

struct MitigatedInfo {
    baseline_watts: f64,
    name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateInstallationCheck {
    Checking,
    Clear,
    Busy,
    Unavailable,
}

pub trait SystemController: Send + Sync {
    fn set_power_plan(&self, plan: &str) -> bool;
    fn set_refresh_rate(&self, hz: u32) -> Option<u32>;
    fn set_app_eco(&self, app_key: &str, enable: bool) -> usize;
    fn set_app_freeze(&self, app_key: &str, freeze: bool) -> usize;
    fn trigger_monitor_off(&self) -> bool;
    fn trigger_sleep(&self) -> bool;
    fn trigger_shutdown_nonforced(&self) -> bool;
    fn dispatch_idle_shutdown(&self, raw: &RawSensorTick, commit_allowed: &dyn Fn() -> bool) -> DispatchResult {
        if !self.can_dispatch_idle_power(raw) || self.has_system_power_hold() || !commit_allowed() {
            return DispatchResult::Revoked;
        }
        if self.trigger_shutdown_nonforced() { DispatchResult::Requested } else { DispatchResult::Failed }
    }
    fn start_sleep_shutdown_timer(&self, _raw: &RawSensorTick, _minutes: u32, _gate: std::sync::Arc<IdleCountdownGate>, _generation: u64) -> StartResult {
        StartResult::OrdinarySleep
    }
    fn cancel_sleep_shutdown_timer(&self, _reason: TimerCancel) -> bool { false }
    fn sleep_shutdown_progress(&self) -> TimerProgress { TimerProgress::Inactive }
    fn sleep_shutdown_status(&self) -> Option<SleepShutdownTimerStatus> { None }
    fn dispatch_sleep_shutdown(&self, _id: u64, _raw: &RawSensorTick, _commit_allowed: &dyn Fn() -> bool) -> DispatchResult {
        DispatchResult::Revoked
    }
    fn preflight_shutdown(
        &self,
        dispatch: &mut dyn FnMut(&dyn Fn() -> bool) -> DispatchResult,
    ) -> Result<DispatchResult, UpdateInstallationCheck> {
        match self.poll_update_installation() {
            UpdateInstallationCheck::Clear => Ok(dispatch(&|| !self.scheduled_wake_takes_priority())),
            outcome => Err(outcome),
        }
    }
    /// A wake reservation takes priority over automatic shutdown.
    fn scheduled_wake_takes_priority(&self) -> bool { false }
    #[cfg(windows)]
    fn invalidate_wake_priority(&self) {}
    fn shutdown_workload_confirmed(&self, raw: &RawSensorTick) -> bool {
        raw.shutdown_workload.is_none_or(|inputs| inputs.confirmed())
    }
    fn can_dispatch_idle_power(&self, _raw: &RawSensorTick) -> bool { true }
    fn poll_update_installation(&self) -> UpdateInstallationCheck {
        UpdateInstallationCheck::Clear
    }
    fn revoke_update_check(&self) {}
    fn has_system_power_hold(&self) -> bool {
        self.system_keep_awake_active()
    }
    fn set_display_keep_awake(&self, _required: bool) {}
    fn update_system_keep_awake(&self, _deadline: Option<std::time::Instant>) -> bool { false }
    fn system_keep_awake_active(&self) -> bool { false }
    fn configure_orca_power(&self, _enabled: bool) {}
    fn orca_power_status(&self) -> Option<crate::types::OrcaPowerStatus> { None }
    fn compute_sample_age_ms(&self, _ts: i64) -> i64 { 0 }
    fn compute_power_epoch(&self) -> Option<u64> { Some(0) }
    fn send_power_countdown_toast(&self, _action: &str, _remaining_sec: u64, _headline: &str, _generation: Option<u64>) {}
    fn send_toast(&self, alert: &ActiveAlertItem, mode: &str);
    fn withdraw_toast(&self, _id: &str) {}
    fn sync_notifications(&self, _enabled: bool, _power_warning: bool) {}
}

#[derive(Default)]
pub struct WindowsSystemController {
    #[cfg(windows)]
    exit_requested: std::sync::Arc<std::sync::atomic::AtomicBool>,
    #[cfg(windows)]
    pub notices: crate::hud::Notifications,
    #[cfg(windows)]
    system_request: std::sync::Arc<crate::system_power_request::SystemPowerRequest>,
    #[cfg(windows)]
    orca_power: std::sync::Mutex<Option<crate::orca_power::OrcaPower>>,
    #[cfg(windows)]
    update_probe: crate::windows_update::WindowsUpdateProbe,
    #[cfg(windows)]
    sleep_shutdown: crate::sleep_shutdown::windows::SleepShutdown,
    #[cfg(windows)]
    wake_priority: crate::wake_schedule::windows::WakePriorityProbe,
}

#[cfg(windows)]
impl WindowsSystemController {
    pub fn with_exit_signal(exit_requested: std::sync::Arc<std::sync::atomic::AtomicBool>) -> Self {
        Self { exit_requested, ..Self::default() }
    }

    pub fn sleep_shutdown_cancel_handle(&self) -> crate::sleep_shutdown::windows::SleepShutdownCancel {
        self.sleep_shutdown.cancel_handle()
    }
}

impl SystemController for WindowsSystemController {
    fn set_power_plan(&self, plan: &str) -> bool {
        crate::sensors::ctl_set_power_plan(plan)
    }
    fn set_refresh_rate(&self, hz: u32) -> Option<u32> {
        crate::sensors::ctl_set_refresh_rate(hz)
    }
    fn set_app_eco(&self, app_key: &str, enable: bool) -> usize {
        crate::sensors::ctl_set_app_eco(app_key, enable)
    }
    fn set_app_freeze(&self, app_key: &str, freeze: bool) -> usize {
        crate::sensors::ctl_set_app_freeze(app_key, freeze)
    }
    fn trigger_monitor_off(&self) -> bool {
        crate::sensors::ctl_monitor_off()
    }
    fn trigger_sleep(&self) -> bool {
        crate::sensors::ctl_sleep()
    }
    fn trigger_shutdown_nonforced(&self) -> bool {
        crate::sensors::ctl_shutdown_nonforced()
    }
    #[cfg(windows)]
    fn dispatch_idle_shutdown(&self, raw: &RawSensorTick, commit_allowed: &dyn Fn() -> bool) -> DispatchResult {
        if self.exit_requested.load(std::sync::atomic::Ordering::Acquire)
            || !self.can_dispatch_idle_power(raw) || self.has_system_power_hold() || !commit_allowed()
        {
            return DispatchResult::Revoked;
        }
        if self.trigger_shutdown_nonforced() { DispatchResult::Requested } else { DispatchResult::Failed }
    }
    #[cfg(windows)]
    fn scheduled_wake_takes_priority(&self) -> bool {
        self.wake_priority.priority()
    }
    #[cfg(windows)]
    fn invalidate_wake_priority(&self) {
        self.wake_priority.invalidate();
    }
    #[cfg(windows)]
    fn start_sleep_shutdown_timer(&self, raw: &RawSensorTick, minutes: u32, gate: std::sync::Arc<IdleCountdownGate>, generation: u64) -> StartResult {
        let holds = self.system_request.clone();
        let exit = self.exit_requested.clone();
        self.sleep_shutdown.begin(minutes, raw.idle_sec, gate, generation, move || {
            !exit.load(std::sync::atomic::Ordering::Acquire) && !holds.active() && !holds.orca_active()
        })
    }
    #[cfg(windows)]
    fn cancel_sleep_shutdown_timer(&self, reason: TimerCancel) -> bool {
        self.sleep_shutdown.cancel(reason)
    }
    #[cfg(windows)]
    fn sleep_shutdown_progress(&self) -> TimerProgress {
        self.sleep_shutdown.progress()
    }
    #[cfg(windows)]
    fn sleep_shutdown_status(&self) -> Option<SleepShutdownTimerStatus> {
        self.sleep_shutdown.status()
    }
    #[cfg(windows)]
    fn dispatch_sleep_shutdown(&self, id: u64, raw: &RawSensorTick, commit_allowed: &dyn Fn() -> bool) -> DispatchResult {
        self.sleep_shutdown.dispatch(id, || {
            !self.exit_requested.load(std::sync::atomic::Ordering::Acquire)
                && !self.has_system_power_hold() && self.can_dispatch_idle_power(raw) && commit_allowed()
        })
    }
    #[cfg(windows)]
    fn preflight_shutdown(
        &self,
        dispatch: &mut dyn FnMut(&dyn Fn() -> bool) -> DispatchResult,
    ) -> Result<DispatchResult, UpdateInstallationCheck> {
        let wake_epoch = self.compute_power_epoch();
        crate::wake_schedule::windows::with_no_pending_wake(Ok(DispatchResult::Revoked), || {
            if wake_epoch.is_none() || self.compute_power_epoch() != wake_epoch {
                return Ok(DispatchResult::Revoked);
            }
            let evidence = self.update_probe.fresh_clear(wake_epoch)?;
            Ok(dispatch(&|| evidence.current(self.compute_power_epoch())))
        })
    }
    #[cfg(windows)]
    fn poll_update_installation(&self) -> UpdateInstallationCheck {
        self.update_probe.poll(self.compute_power_epoch())
    }
    #[cfg(windows)]
    fn revoke_update_check(&self) {
        self.update_probe.revoke();
    }
    #[cfg(windows)]
    fn has_system_power_hold(&self) -> bool {
        self.system_request.active() || self.system_request.orca_active()
    }
    #[cfg(windows)]
    fn shutdown_workload_confirmed(&self, raw: &RawSensorTick) -> bool {
        raw.shutdown_workload.is_some_and(|inputs| inputs.confirmed())
    }
    fn can_dispatch_idle_power(&self, raw: &RawSensorTick) -> bool {
        let age_ms = Local::now().timestamp_millis().saturating_sub(raw.ts);
        if !(0..=5_000).contains(&age_ms) {
            return false;
        }
        #[cfg(windows)]
        {
            crate::sensors::read_idle_sec() >= raw.idle_sec.max(3.0) - 0.25
        }
        #[cfg(not(windows))]
        {
            raw.idle_sec >= 3.0
        }
    }
    fn set_display_keep_awake(&self, required: bool) {
        crate::media_activity::set_display_keep_awake_request(required);
    }
    #[cfg(windows)]
    fn update_system_keep_awake(&self, deadline: Option<std::time::Instant>) -> bool {
        self.system_request.update(deadline)
    }
    #[cfg(windows)]
    fn system_keep_awake_active(&self) -> bool {
        self.system_request.active()
    }
    #[cfg(windows)]
    fn configure_orca_power(&self, enabled: bool) {
        let Ok(mut monitor) = self.orca_power.lock() else { return };
        if enabled && monitor.is_none() {
            *monitor = crate::orca_power::OrcaPower::start(self.system_request.clone());
        } else if !enabled {
            if let Some(worker) = monitor.take() { worker.stop(); }
        }
    }
    #[cfg(windows)]
    fn orca_power_status(&self) -> Option<crate::types::OrcaPowerStatus> {
        use crate::types::OrcaPowerStatus;
        let monitor = self.orca_power.lock().ok()?;
        let status = monitor.as_ref().map_or(OrcaPowerStatus::Off, |worker| worker.status());
        Some(if status == OrcaPowerStatus::Holding && !self.system_request.orca_active() {
            OrcaPowerStatus::Starting
        } else {
            status
        })
    }
    #[cfg(windows)]
    fn compute_sample_age_ms(&self, ts: i64) -> i64 {
        Local::now().timestamp_millis().saturating_sub(ts)
    }
    #[cfg(windows)]
    fn compute_power_epoch(&self) -> Option<u64> {
        crate::system_power_request::last_wake_time()
    }
    fn send_power_countdown_toast(&self, action: &str, remaining_sec: u64, headline: &str, generation: Option<u64>) {
        // Safety actions must reach Windows immediately, even with the display off.
        // Never put them behind the mascot's queue, animation or fullscreen gate.
        send_power_countdown_native_toast(action, remaining_sec, headline, generation);
        #[cfg(windows)]
        self.notices.sync(true, true);
    }
    fn send_toast(&self, alert: &ActiveAlertItem, mode: &str) {
        #[cfg(windows)]
        self.notices.send(alert, mode);
        #[cfg(not(windows))]
        send_native_notification(
            &alert.title, &alert.body, Some(&alert.id), alert.reminder_interval_min,
            get_mode_meta(mode).name,
        );
    }
    #[cfg(windows)]
    fn withdraw_toast(&self, id: &str) {
        self.notices.withdraw(id);
    }
    #[cfg(windows)]
    fn sync_notifications(&self, enabled: bool, power_warning: bool) {
        self.notices.sync(enabled, power_warning);
    }
}

#[cfg(target_os = "windows")]
fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(target_os = "linux")]
pub fn send_native_notification(
    title: &str,
    body: &str,
    _alert_id: Option<&str>,
    _reminder_min: u32,
    _mode_label: &str,
) {
    let t = title.to_string();
    let b = body.to_string();
    std::thread::spawn(move || {
        let _ = Command::new("notify-send")
            .args(["-a", "WattPulse", &t, &b])
            .status();
    });
}

#[cfg(target_os = "macos")]
pub fn send_native_notification(
    title: &str,
    body: &str,
    _alert_id: Option<&str>,
    _reminder_min: u32,
    _mode_label: &str,
) {
    let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let script = format!(
        "display notification \"{}\" with title \"{}\"",
        esc(body),
        esc(title)
    );
    std::thread::spawn(move || {
        let _ = Command::new("osascript").args(["-e", &script]).status();
    });
}

/// Sends a Windows 11 native XML toast notification with a persistent `Dismiss (Không nhắc nữa)`
/// button routed back via `wattpulse://dismiss/<alert_id>`.
#[cfg(target_os = "windows")]
pub fn send_windows_native_toast(
    title: &str,
    body: &str,
    alert_id: Option<&str>,
    reminder_min: u32,
    mode_label: &str,
) {
    let t = xml_escape(title);
    let b = xml_escape(body);
    let attr = xml_escape(&format!(
        "WattPulse · {} · Nhắc lại sau {} phút",
        mode_label, reminder_min
    ));

    let actions_xml = if let Some(aid) = alert_id {
        let dismiss_uri = format!("wattpulse://dismiss/{}", url_encode_simple(aid));
        format!(
            "<actions>\
               <action content=\"Mở WattPulse\" activationType=\"protocol\" arguments=\"wattpulse://open\"/>\
               <action content=\"Tắt lời nhắc\" activationType=\"protocol\" arguments=\"{}\"/>\
             </actions>",
            xml_escape(&dismiss_uri)
        )
    } else {
        "<actions><action content=\"Mở WattPulse\" activationType=\"protocol\" arguments=\"wattpulse://open\"/></actions>".to_string()
    };

    let toast_xml = format!(
        "<toast activationType=\"protocol\" launch=\"wattpulse://open\">\
           <audio silent=\"true\"/>\
           <visual><binding template=\"ToastGeneric\">\
             <text>{t}</text>\
             <text>{b}</text>\
             <text placement=\"attribution\">{attr}</text>\
           </binding></visual>\
           {actions_xml}\
         </toast>"
    );

    let xml_escaped_ps = toast_xml.replace('\'', "''");
    let script = format!(
        "[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null;\
         [Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null;\
         $xml = New-Object Windows.Data.Xml.Dom.XmlDocument;\
         $xml.LoadXml('{xml_escaped_ps}');\
         $toast = [Windows.UI.Notifications.ToastNotification]::new($xml);\
         [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('com.wattpulse.pcenergy').Show($toast);"
    );

    // Fire-and-forget on background thread so toast UI never stalls telemetry
    std::thread::spawn(move || {
        let _ = Command::new("powershell.exe")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    });
}

#[cfg(target_os = "windows")]
fn url_encode_simple(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

#[cfg(target_os = "windows")]
pub fn send_power_countdown_native_toast(action: &str, remaining_sec: u64, headline: &str, generation: Option<u64>) {
    let timed = action == "sleep_shutdown";
    let act_vi = if action == "shutdown" || timed {
        "Tắt máy an toàn"
    } else {
        "Chuyển sang chế độ Ngủ"
    };
    let title = xml_escape(&format!("WattPulse — Sắp {act_vi} ({remaining_sec}s)"));
    let body = xml_escape(headline);
    let (cancel_uri, snooze) = if timed {
        let Some(id) = generation else { return };
        (format!("wattpulse://cancel-sleep-timer/{id}"), String::new())
    } else {
        let Some(id) = generation else { return };
        (format!("wattpulse://cancel-power/{id}"), format!(r#"<action content="Hoãn 15 phút" activationType="protocol" arguments="wattpulse://snooze-power/{id}"/>"#))
    };
    let attr_raw = if timed {
        "Chạm chuột/phím hoặc bấm Hủy để dừng yêu cầu tắt máy".into()
    } else if action == "shutdown" {
        format!("Lệnh không ép đóng ({NONFORCED_SHUTDOWN_COMMAND_PREVIEW})")
    } else {
        "Chạm chuột/phím hoặc bấm Hủy / Hoãn 15 phút để giữ máy thức".into()
    };
    let attr = xml_escape(&attr_raw);
    let toast_xml = format!(
        "<toast activationType=\"protocol\" launch=\"wattpulse://open\">\
           <visual><binding template=\"ToastGeneric\">\
             <text>{title}</text>\
             <text>{body}</text>\
             <text placement=\"attribution\">{attr}</text>\
           </binding></visual>\
           <actions>\
             <action content=\"Hủy lần này\" activationType=\"protocol\" arguments=\"{cancel_uri}\"/>\
             {snooze}\
             <action content=\"Mở WattPulse\" activationType=\"protocol\" arguments=\"wattpulse://open\"/>\
           </actions>\
         </toast>"
    );
    let xml_escaped_ps = toast_xml.replace('\'', "''");
    let script = format!(
        "[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null;\
         [Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null;\
         $xml = New-Object Windows.Data.Xml.Dom.XmlDocument;\
         $xml.LoadXml('{xml_escaped_ps}');\
         $toast = [Windows.UI.Notifications.ToastNotification]::new($xml);\
         [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('com.wattpulse.pcenergy').Show($toast);"
    );
    std::thread::spawn(move || {
        let _ = Command::new("powershell.exe")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    });
}

#[cfg(not(target_os = "windows"))]
pub fn send_power_countdown_native_toast(action: &str, remaining_sec: u64, headline: &str, _generation: Option<u64>) {
    let timed = action == "sleep_shutdown";
    let act_vi = if action == "shutdown" || timed {
        "Tắt máy"
    } else {
        "Ngủ"
    };
    send_native_notification(
        &format!("WattPulse — Sắp {act_vi} ({remaining_sec}s)"),
        headline,
        None,
        15,
        "Nguồn",
    );
}

/// Resolves a human-readable app name responsible for the current Auto-Boost trigger.
pub fn resolve_boost_app_name(raw: &RawSensorTick, reason: &str) -> String {
    let fg_key = raw.foreground_app_key.to_lowercase();
    let fg_app = raw
        .apps
        .iter()
        .find(|a| a.is_foreground || (!fg_key.is_empty() && a.app_key.eq_ignore_ascii_case(&fg_key)));

    if reason.starts_with("Game") {
        if let Some(game) = raw
            .apps
            .iter()
            .filter(|a| {
                a.category.as_deref() == Some("game")
                    || canonicalize_app_identity(&a.app_key, Some(&a.name), Some(&a.exe_name))
                        .map(|c| c.is_game)
                        .unwrap_or(false)
            })
            .max_by(|a, b| {
                let score = |x: &crate::types::AppLiveMetric| {
                    (if x.is_foreground { 1000.0 } else { 0.0 }) + x.gpu_pct * 5.0 + x.watts
                };
                score(a)
                    .partial_cmp(&score(b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        {
            if !game.name.trim().is_empty() {
                return game.name.clone();
            }
        }
    } else if reason.starts_with("Render") {
        if let Some(creative) = raw
            .apps
            .iter()
            .filter(|a| {
                a.category.as_deref() == Some("creative")
                    || canonicalize_app_identity(&a.app_key, Some(&a.name), Some(&a.exe_name))
                        .map(|c| c.is_render_creative)
                        .unwrap_or(false)
            })
            .max_by(|a, b| {
                let score = |x: &crate::types::AppLiveMetric| {
                    (if x.is_foreground { 1000.0 } else { 0.0 }) + x.watts + x.gpu_pct + x.cpu_pct
                };
                score(a)
                    .partial_cmp(&score(b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        {
            if !creative.name.trim().is_empty() {
                return creative.name.clone();
            }
        }
    }

    if let Some(fg) = fg_app {
        if !fg.name.trim().is_empty() {
            return fg.name.clone();
        }
    }
    if !raw.foreground_title.trim().is_empty() {
        return raw.foreground_title.chars().take(36).collect();
    }
    reason.to_string()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BoostTransitionEvent {
    Activated {
        reason: String,
        app_name: String,
    },
    Deactivated {
        prev_reason: String,
        returned_mode: String,
    },
}

pub struct TickAutomationOutput {
    pub automation: AutomationLiveState,
    pub budget: BudgetProgressSummary,
    pub savings_eval: TickSavingsEvaluation,
    pub dt_sec: f64,
    pub calibrating: bool,
    pub calibration_step_label: Option<String>,
    pub auto_switched_mode: Option<String>,
    pub boost_transition: Option<BoostTransitionEvent>,
}

/// One linearization point for user veto versus native dispatch. The engine is
/// the sole issuer; UI/notification callbacks can only veto the exact published
/// generation, without acquiring AppCore or the scheduler/update locks.
pub struct IdleCountdownGate {
    state: std::sync::atomic::AtomicU64,
}

impl IdleCountdownGate {
    const CANCELLED: u64 = 1;
    const COMMITTED: u64 = 2;
    const REVOKED: u64 = 3;

    fn new() -> Self { Self { state: Default::default() } }
    fn open(&self, generation: u64) {
        self.state.store(generation << 2, std::sync::atomic::Ordering::SeqCst);
    }
    fn retire(&self) { self.state.store(0, std::sync::atomic::Ordering::SeqCst); }
    fn transition(&self, generation: u64, next: u64) -> bool {
        use std::sync::atomic::Ordering::SeqCst;
        if generation == 0 || generation > u64::MAX >> 2 { return false; }
        let open = generation << 2;
        self.state.compare_exchange(open, open | next, SeqCst, SeqCst).is_ok()
    }
    pub fn cancel(&self, generation: u64) -> bool { self.transition(generation, Self::CANCELLED) }
    pub(crate) fn commit(&self, generation: u64) -> bool { self.transition(generation, Self::COMMITTED) }
    pub(crate) fn revoke(&self, generation: u64) { self.transition(generation, Self::REVOKED); }
    fn is_open(&self, generation: u64) -> bool {
        generation != 0 && generation <= u64::MAX >> 2
            && self.state.load(std::sync::atomic::Ordering::SeqCst) == (generation << 2)
    }
    fn cancelled(&self, generation: u64) -> bool {
        generation != 0 && generation <= u64::MAX >> 2
            && self.state.load(std::sync::atomic::Ordering::SeqCst) == ((generation << 2) | Self::CANCELLED)
    }
}

pub struct PowerAutomationEngine {
    ctl: Box<dyn SystemController>,
    active_power_plan: String,
    current_refresh_hz: u32,
    supported_refresh_rates: Vec<u32>,

    boost_active: bool,
    boost_reason: Option<String>,
    boost_trigger_app_key: Option<String>,
    boost_candidate_since_ts: Option<i64>,
    last_boost_trigger_ts: i64,
    last_auto_mode_switch_ts: i64,
    manual_override_until_trigger_clears: bool,
    manual_override_clear_since_ts: Option<i64>,

    waste_track: HashMap<String, WasteEntry>,
    throttled_apps: HashMap<String, MitigatedInfo>,
    frozen_apps: HashMap<String, MitigatedInfo>,

    stats_date_key: String,
    estimated_saved_wh_today: f64,
    afk_waste_wh_today: f64,
    last_tick_ts: i64,
    monitor_turned_off_for_idle: bool,
    expected_monitor_on_watts: f64,
    smoothed_saved_w: f64,

    // 12-second real-time A/B baseline calibration state
    pub calibrating: bool,
    pub calibration_phase: u8, // 0=none, 1=freedom, 2=setup
    pub calibration_step_label: String,
    pub calib_freedom_watts: Vec<f64>,
    pub calib_setup_watts: Vec<f64>,
    pub calib_bucket_id: String,
    pub calib_app_key: String,
    pub calib_app_name: String,
    pub calib_freedom_hz: u32,
    pub calib_setup_hz: u32,

    active_alerts: HashMap<String, ActiveAlertItem>,
    dismissed_runtime: HashSet<String>,
    one_shot_action_keys: HashSet<String>,
    recent_logs: Vec<AutomationLogItem>,
    idle_engine: IdlePolicyEngine,
    idle_countdown_gate: std::sync::Arc<IdleCountdownGate>,
    idle_countdown_generation: Option<(u64, String, u64)>,
    idle_sleep_handoff: bool,
    idle_sleep_veto_pending_cleanup: bool,
    next_idle_generation: u64,
    sleep_timer_profile: Option<(StageProfileConfig, IdleAutomationPolicy)>,
    wake_had_priority: bool,
    editing_wake_schedule: bool,
    sleep_timer_notice: Option<u64>,
    last_keep_awake_set: bool,
    system_keep_awake: crate::system_keep_awake::SystemKeepAwakePolicy,
    system_power_epoch: Option<u64>,
}

impl PowerAutomationEngine {
    pub fn new(ctl: Box<dyn SystemController>) -> Self {
        Self {
            ctl,
            active_power_plan: "balanced".into(),
            current_refresh_hz: 60,
            supported_refresh_rates: Vec::new(),
            boost_active: false,
            boost_reason: None,
            boost_trigger_app_key: None,
            boost_candidate_since_ts: None,
            last_boost_trigger_ts: 0,
            last_auto_mode_switch_ts: 0,
            manual_override_until_trigger_clears: false,
            manual_override_clear_since_ts: None,
            waste_track: HashMap::new(),
            throttled_apps: HashMap::new(),
            frozen_apps: HashMap::new(),
            stats_date_key: String::new(),
            estimated_saved_wh_today: 0.0,
            afk_waste_wh_today: 0.0,
            last_tick_ts: 0,
            monitor_turned_off_for_idle: false,
            expected_monitor_on_watts: 45.0,
            smoothed_saved_w: 0.0,
            calibrating: false,
            calibration_phase: 0,
            calibration_step_label: String::new(),
            calib_freedom_watts: Vec::new(),
            calib_setup_watts: Vec::new(),
            calib_bucket_id: "desktop-light".into(),
            calib_app_key: String::new(),
            calib_app_name: String::new(),
            calib_freedom_hz: 60,
            calib_setup_hz: 60,
            active_alerts: HashMap::new(),
            dismissed_runtime: HashSet::new(),
            one_shot_action_keys: HashSet::new(),
            recent_logs: Vec::new(),
            idle_engine: IdlePolicyEngine::new(),
            idle_countdown_gate: std::sync::Arc::new(IdleCountdownGate::new()),
            idle_countdown_generation: None,
            idle_sleep_handoff: false,
            idle_sleep_veto_pending_cleanup: false,
            // RandomState supplies process-local randomized seeds. No stale
            // notification from a previous process should reuse a small counter.
            next_idle_generation: {
                use std::hash::{BuildHasher, Hasher};
                let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
                hasher.write_u32(std::process::id());
                (hasher.finish() & (u64::MAX >> 3)).max(1)
            },
            sleep_timer_profile: None,
            wake_had_priority: false,
            editing_wake_schedule: false,
            sleep_timer_notice: None,
            last_keep_awake_set: false,
            system_keep_awake: Default::default(),
            system_power_epoch: None,
        }
    }

    pub fn add_log(&mut self, kind: &str, message: String) {
        self.recent_logs.insert(
            0,
            AutomationLogItem {
                ts: Local::now().timestamp_millis(),
                kind: kind.into(),
                message,
            },
        );
        if self.recent_logs.len() > 20 {
            self.recent_logs.pop();
        }
    }

    /// Applies an explicit user-selected power mode, immediately cancelling any active
    /// Auto-Boost or 90s hold and suppressing re-boost for the current trigger session
    /// until the game/render workload closes. Returns `true` if an active Auto-Boost was cancelled.
    pub fn apply_manual_mode(&mut self, mode: &str, settings: &AppSettings) -> bool {
        let was_boosted = self.boost_active;
        let had_candidate = self.boost_candidate_since_ts.is_some();
        self.boost_active = false;
        self.boost_reason = None;
        self.boost_trigger_app_key = None;
        self.boost_candidate_since_ts = None;
        self.manual_override_clear_since_ts = None;
        self.manual_override_until_trigger_clears =
            mode != "freedom" && (was_boosted || had_candidate);

        let reason = if was_boosted && mode != "freedom" {
            Some("Hủy Auto-Boost thủ công")
        } else {
            None
        };
        self.apply_mode(mode, settings, reason);
        was_boosted
    }

    pub fn active_power_plan(&self) -> &str {
        &self.active_power_plan
    }

    pub fn current_refresh_hz(&self) -> u32 {
        self.current_refresh_hz
    }

    pub fn apply_mode(&mut self, mode: &str, settings: &AppSettings, reason: Option<&str>) {
        let meta = get_mode_meta(mode);
        let pa = &settings.power_automation;

        if self.ctl.set_power_plan(meta.windows_plan) {
            self.active_power_plan = meta.windows_plan.into();
        }

        if pa.allow_refresh_rate_switch && self.supported_refresh_rates.len() > 1 {
            let desired_hz = resolve_mode_target_hz(mode, &self.supported_refresh_rates);
            if desired_hz != self.current_refresh_hz {
                if let Some(applied) = self.ctl.set_refresh_rate(desired_hz) {
                    self.current_refresh_hz = applied;
                }
            }
        }

        if mode == "freedom" {
            self.restore_all_mitigated_apps();
        }

        let hz_suffix = if pa.allow_refresh_rate_switch {
            format!(" · {}Hz", self.current_refresh_hz)
        } else {
            String::new()
        };
        let msg = if let Some(r) = reason {
            format!("{r} → Chế độ {} ({}{hz_suffix})", meta.name, meta.windows_plan_label)
        } else {
            format!("Đã chuyển sang chế độ {} ({}{hz_suffix})", meta.name, meta.windows_plan_label)
        };
        self.add_log("mode", msg);
    }

    pub fn mitigate_app(&mut self, app_key: &str, action: &str, live_watts: f64, app_name: &str) -> usize {
        let key = crate::app_catalog::canonicalize_app_identity(app_key, None, None)
            .map(|app| app.app_key)
            .unwrap_or_else(|| app_key.trim().to_lowercase());
        match action {
            "restore" => {
                let mut affected = 0;
                if self.frozen_apps.remove(&key).is_some() {
                    affected += self.ctl.set_app_freeze(&key, false);
                }
                if self.throttled_apps.remove(&key).is_some() {
                    affected += self.ctl.set_app_eco(&key, false);
                }
                self.add_log("saver", format!("Đã khôi phục hiệu năng bình thường cho {app_name}"));
                affected
            }
            "freeze" => {
                if crate::idle_policy::is_workload_candidate(&key, None) {
                    return 0;
                }
                let affected = self.ctl.set_app_freeze(&key, true);
                if affected > 0 {
                    self.frozen_apps.insert(
                        key.clone(),
                        MitigatedInfo {
                            baseline_watts: live_watts.max(5.0),
                            name: app_name.into(),
                        },
                    );
                    self.throttled_apps.remove(&key);
                    self.add_log(
                        "saver",
                        format!("Đã tạm đóng băng {app_name} (tiết kiệm ~{live_watts:.1} W)"),
                    );
                }
                affected
            }
            _ => {
                let affected = self.ctl.set_app_eco(&key, true);
                if affected > 0 {
                    self.throttled_apps.insert(
                        key.clone(),
                        MitigatedInfo {
                            baseline_watts: live_watts.max(4.0),
                            name: app_name.into(),
                        },
                    );
                    self.add_log(
                        "saver",
                        format!("Đã bật Windows EcoQoS (Efficiency Mode) cho {app_name}"),
                    );
                }
                affected
            }
        }
    }

    pub fn restore_all_mitigated_apps(&mut self) {
        let frozen_keys: Vec<String> = self.frozen_apps.keys().cloned().collect();
        let eco_keys: Vec<String> = self.throttled_apps.keys().cloned().collect();
        for k in frozen_keys {
            self.ctl.set_app_freeze(&k, false);
        }
        for k in eco_keys {
            self.ctl.set_app_eco(&k, false);
        }
        self.frozen_apps.clear();
        self.throttled_apps.clear();
    }

    pub fn is_monitor_off_for_idle(&self, idle_sec: f64) -> bool {
        self.monitor_turned_off_for_idle
            && (idle_sec >= 15.0 || self.idle_engine.is_manual_monitor_off_latched())
    }

    pub fn trigger_monitor_off(&mut self) -> bool {
        let ok = self.ctl.trigger_monitor_off();
        if ok {
            let mon_w = self.expected_monitor_on_watts.round() as i32;
            self.add_log(
                "display",
                format!("Đã tắt màn hình để tiết kiệm điện tức thì (~{mon_w} W)"),
            );
        }
        ok
    }

    /// Explicit manual "Tắt màn hình ngay" override (AC-09): latches manual display-off until
    /// next real user input, releases any active OS display keep-awake request, and turns off monitor.
    pub fn trigger_manual_monitor_off(&mut self, now_ms: i64, dry_run: bool) -> bool {
        if dry_run {
            self.add_log("display", "Diễn tập (Dry-run): sẽ tắt màn hình ngay".into());
            return true;
        }
        if self.last_keep_awake_set {
            self.ctl.set_display_keep_awake(false);
            self.last_keep_awake_set = false;
        }
        self.reset_idle_countdown_warning(now_ms);
        let ok = self.trigger_monitor_off();
        if ok {
            self.idle_engine.on_manual_monitor_off(now_ms);
        }
        self.monitor_turned_off_for_idle = self.idle_engine.is_monitor_off_for_idle();
        ok
    }

    pub fn idle_countdown_handle(&self) -> std::sync::Arc<IdleCountdownGate> {
        self.idle_countdown_gate.clone()
    }

    fn retire_idle_countdown(&mut self) {
        self.idle_countdown_gate.retire();
        self.idle_countdown_generation = None;
        self.idle_sleep_handoff = false;
    }

    fn close_idle_countdown(&mut self) -> bool {
        if let Some((generation, _, _)) = self.idle_countdown_generation.as_ref() {
            self.idle_countdown_gate.revoke(*generation);
            let applied = self.consume_idle_countdown_veto();
            self.retire_idle_countdown();
            applied
        } else {
            false
        }
    }

    fn idle_sleep_handoff_live(&self) -> bool {
        self.idle_sleep_handoff && self.generation_for_action("sleep")
            // Preserve a winning late veto until the next core turn consumes
            // it, even when the published countdown has already disappeared.
            .is_some_and(|id| self.idle_countdown_gate.is_open(id) || self.idle_countdown_gate.cancelled(id))
    }

    fn reconcile_idle_countdown(&mut self, action: Option<&str>, dispatching: bool, new_countdown: bool) -> bool {
        if let Some(action) = action {
            if !new_countdown && self.idle_countdown_generation.as_ref().is_some_and(|(_, old, episode)|
                old == action && *episode == self.idle_engine.idle_episode_id()) { return false; }
            if self.close_idle_countdown() {
                // The pure tick may already have emitted a different warning.
                // Discard it and reanchor; a later token needs a full warning.
                self.idle_engine.reset_after_wake_schedule_change(self.last_tick_ts);
                return true;
            }
            if let Some(next) = self.next_idle_generation.checked_add(1).filter(|id| *id <= u64::MAX >> 2) {
                self.next_idle_generation = next;
                self.idle_countdown_gate.open(next);
                self.idle_countdown_generation = Some((next, action.into(), self.idle_engine.idle_episode_id()));
            }
        } else if !dispatching && !self.idle_sleep_handoff_live() {
            return self.close_idle_countdown();
        }
        false
    }

    fn generation_for_action(&self, action: &str) -> Option<u64> {
        self.idle_countdown_generation.as_ref().filter(|(_, old, episode)| old == action && *episode == self.idle_engine.idle_episode_id()).map(|(id, _, _)| *id)
    }

    fn attach_idle_countdown_generation(&self, status: &mut IdleAutomationLiveStatus) {
        if let Some(pending) = status.pending_countdown.as_mut() {
            pending.generation = self.generation_for_action(&pending.action)
                .filter(|id| self.idle_countdown_gate.is_open(*id)).map(|id| id.to_string());
            if pending.generation.is_none() && !status.dry_run_active {
                pending.can_cancel = false;
                pending.can_snooze = false;
            }
        }
    }

    /// Apply a previously won atomic veto only to its exact countdown. If a
    /// preflight already moved the FSM to Requested, restore its cancellable
    /// stage first; the native dispatch has been vetoed by the same gate.
    pub fn apply_idle_countdown_veto(&mut self, generation: u64, snooze: Option<u32>) -> bool {
        let Some((id, action, episode)) = self.idle_countdown_generation.clone() else { return false; };
        if id != generation || !self.idle_countdown_gate.cancelled(generation) { return false; }
        if self.idle_sleep_handoff {
            self.ctl.cancel_sleep_shutdown_timer(TimerCancel::Manual);
            self.sleep_timer_profile = None;
            self.sleep_timer_notice = None;
            self.idle_sleep_veto_pending_cleanup = true;
        }
        if self.idle_engine.idle_episode_id() != episode {
            self.retire_idle_countdown();
            return false;
        }
        // A snooze is acknowledged only when the exact current action can be
        // snoozed. Otherwise apply the old-action veto (safe, but not snoozed).
        self.ctl.revoke_update_check();
        if let Some(minutes) = snooze {
            let mins = minutes.clamp(1, 120);
            if self.idle_engine.snooze_action_for_episode(episode, &action, mins) {
                self.retire_idle_countdown();
                self.add_log("display", format!("Đã hoãn đếm ngược nghỉ nguồn thêm {mins} phút"));
                return true;
            }
        }
        let applied = self.idle_engine.cancel_action_for_episode(episode, &action);
        if applied {
            self.add_log("display", "Đã hủy đếm ngược nghỉ nguồn cho phiên không thao tác hiện tại".into());
        }
        self.retire_idle_countdown();
        applied && snooze.is_none()
    }

    fn consume_idle_countdown_veto(&mut self) -> bool {
        let Some((generation, _, _)) = self.idle_countdown_generation.as_ref() else { return false; };
        self.apply_idle_countdown_veto(*generation, None)
    }

    pub fn cancel_power_countdown(&mut self) -> bool {
        self.ctl.revoke_update_check();
        let cancelled = self.idle_engine.cancel_countdown();
        if cancelled {
            self.retire_idle_countdown();
            self.add_log(
                "display",
                "Đã hủy đếm ngược nghỉ nguồn cho phiên không thao tác hiện tại".into(),
            );
        }
        cancelled
    }

    #[cfg(test)]
    pub fn cancel_sleep_timer(&self) -> bool {
        let cancelled = self.ctl.cancel_sleep_shutdown_timer(TimerCancel::Manual);
        if cancelled {
            self.ctl.revoke_update_check();
        }
        cancelled
    }

    /// Retire an old warning only together with its countdown state. Revoking
    /// first linearizes against concurrent user veto; preserve one already won.
    fn reset_idle_countdown_warning(&mut self, now_ms: i64) {
        if self.idle_countdown_generation.is_some() {
            self.close_idle_countdown();
            self.idle_engine.reset_after_wake_schedule_change(now_ms);
            self.ctl.revoke_update_check();
        }
    }

    pub fn invalidate_sleep_timer_settings(&mut self) {
        // Use the last sample anchor; the next tick evaluates the changed
        // settings and must present a complete new warning, never a silent
        // token replacement at the old countdown deadline.
        self.reset_idle_countdown_warning(self.last_tick_ts);
        if self.ctl.cancel_sleep_shutdown_timer(TimerCancel::Settings) {
            self.ctl.revoke_update_check();
        }
    }

    #[cfg(windows)]
    pub fn begin_wake_edit(&mut self, now_ms: i64) -> bool {
        if self.editing_wake_schedule {
            return false;
        }
        self.editing_wake_schedule = true;
        self.reset_idle_countdown_warning(now_ms);
        self.ctl.invalidate_wake_priority();
        self.ctl.cancel_sleep_shutdown_timer(TimerCancel::WakePriority);
        self.ctl.revoke_update_check();
        self.idle_engine.reset_after_wake_schedule_change(now_ms);
        true
    }

    #[cfg(windows)]
    pub fn finish_wake_edit(&mut self) {
        self.ctl.invalidate_wake_priority();
        self.editing_wake_schedule = false;
    }

    pub fn snooze_power_countdown(&mut self, minutes: u32) -> bool {
        self.ctl.revoke_update_check();
        let mins = minutes.clamp(1, 120);
        let snoozed = self.idle_engine.snooze_countdown(mins);
        if snoozed {
            self.retire_idle_countdown();
            self.add_log(
                "display",
                format!("Đã hoãn đếm ngược nghỉ nguồn thêm {mins} phút"),
            );
        }
        snoozed
    }

    pub fn run_idle_rule_diagnostic(
        &self,
        raw: &RawSensorTick,
        settings: &AppSettings,
        now_ms: i64,
    ) -> IdleAutomationLiveStatus {
        let mut status = self.idle_engine
            .diagnostic_snapshot(raw, &settings.power_automation, now_ms);
        status.system_keep_awake_active = self.ctl.system_keep_awake_active();
        status.orca_power_status = self.ctl.orca_power_status();
        self.attach_sleep_timer_status(&mut status);
        self.attach_idle_countdown_generation(&mut status);
        status
    }

    fn attach_sleep_timer_status(&self, status: &mut IdleAutomationLiveStatus) {
        status.sleep_shutdown_timer = self.ctl.sleep_shutdown_status();
        if status.sleep_shutdown_timer.as_ref().is_some_and(|timer| timer.can_cancel || status.stage == "sleeping") {
            status.status_headline_vi = "Hẹn giờ Ngủ → Tắt máy".into();
        }
    }

    pub fn release_system_keep_awake(&mut self) {
        self.system_keep_awake = Default::default();
        self.system_power_epoch = None;
        self.ctl.update_system_keep_awake(None);
    }

    fn sync_system_keep_awake(&mut self, raw: &RawSensorTick, policy: &IdleAutomationPolicy) -> bool {
        use crate::system_keep_awake::{policy_enabled, MAX_SAMPLE_GAP_MS};
        if !policy_enabled(policy) {
            self.release_system_keep_awake();
            return false;
        }
        let age = self.ctl.compute_sample_age_ms(raw.ts);
        let epoch = self.ctl.compute_power_epoch();
        if epoch.is_none() || !(0..MAX_SAMPLE_GAP_MS).contains(&age) || raw.ts <= 0
            || self.system_power_epoch.is_some_and(|previous| Some(previous) != epoch)
        {
            self.release_system_keep_awake();
            self.system_power_epoch = epoch;
            return false;
        }
        self.system_power_epoch = epoch;
        let remaining = self.system_keep_awake.update(true, raw.ts, &raw.compute_processes);
        let lease_ms = remaining.saturating_sub(age as u64);
        let deadline = (lease_ms > 0).then(|| {
            std::time::Instant::now() + std::time::Duration::from_millis(lease_ms)
        });
        self.ctl.update_system_keep_awake(deadline)
    }

    pub fn release_keep_awake_on_exit(&mut self) {
        self.close_idle_countdown();
        self.ctl.cancel_sleep_shutdown_timer(TimerCancel::Lifecycle);
        self.ctl.revoke_update_check();
        self.ctl.configure_orca_power(false);
        self.release_system_keep_awake();
        self.ctl.set_display_keep_awake(false);
        self.last_keep_awake_set = false;
    }

    pub fn configure_orca_power(&self, policy: &IdleAutomationPolicy) {
        self.ctl.configure_orca_power(policy.enabled && policy.keep_system_awake_for_orca && !policy.dry_run);
    }

    pub fn dismiss_alert(&mut self, alert_id: &str) {
        let clean = alert_id.trim();
        if clean.is_empty() {
            return;
        }
        let prev = self.active_alerts.remove(clean);
        self.ctl.withdraw_toast(clean);
        if clean != "test-alert" {
            self.dismissed_runtime.insert(clean.to_string());
        }
        let msg = if let Some(p) = prev {
            format!("Đã Dismiss \"{}\" — sẽ không gửi thông báo này nữa", p.title)
        } else {
            format!("Đã Dismiss cảnh báo ({clean}) — sẽ không gửi lại nữa")
        };
        self.add_log("budget", msg);
    }

    pub fn restore_dismissed_alerts(&mut self) {
        self.dismissed_runtime.clear();
        self.add_log("budget", "Đã bật lại toàn bộ các cảnh báo từng Dismiss".into());
    }

    pub fn send_test_notification(&mut self, settings: &AppSettings) {
        let now_ms = Local::now().timestamp_millis();
        let mode = settings.power_automation.active_mode.as_str();
        let interval_min = get_alert_reminder_interval_min(mode, "warning");
        let alert = ActiveAlertItem {
            id: "test-alert".into(),
            title: "Đã nhận thông báo thử!".into(),
            body: if settings.budget.notify_enabled {
                format!("Mình sẽ nhắc lại sau {interval_min} phút.")
            } else {
                "Bạn đang tắt lời nhắc tự động.".into()
            },
            severity: "warning".into(),
            reminder_interval_min: interval_min,
            last_sent_ts: now_ms,
            next_remind_ts: now_ms + (interval_min as i64) * 60_000,
            send_count: 1,
        };
        self.ctl.send_toast(&alert, mode);
        self.active_alerts.insert(alert.id.clone(), alert);
    }

    pub fn finish_calibration_record(&mut self, compare_mode: &str) -> Option<CalibrationRecord> {
        if self.calib_freedom_watts.is_empty() || self.calib_setup_watts.is_empty() {
            return None;
        }
        let avg = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        let freedom_w = (avg(&self.calib_freedom_watts) * 10.0).round() / 10.0;
        let setup_w = (avg(&self.calib_setup_watts) * 10.0).round() / 10.0;
        let saved_w = ((freedom_w - setup_w).max(0.0) * 10.0).round() / 10.0;
        let rec = CalibrationRecord {
            ts: Local::now().timestamp_millis(),
            bucket_id: self.calib_bucket_id.clone(),
            bucket_label: workload_bucket_label(&self.calib_bucket_id).into(),
            app_key: if self.calib_app_key.is_empty() {
                "desktop".into()
            } else {
                self.calib_app_key.clone()
            },
            app_name: if self.calib_app_name.is_empty() {
                "Desktop".into()
            } else {
                self.calib_app_name.clone()
            },
            freedom_watts: freedom_w,
            setup_watts: setup_w,
            saved_watts: saved_w,
            setup_mode: compare_mode.into(),
            freedom_hz: self.calib_freedom_hz,
            setup_hz: self.calib_setup_hz,
        };
        let meta = get_mode_meta(compare_mode);
        self.add_log(
            "mode",
            format!(
                "Đối chuẩn thực tế ({}): Tự do {:.1}W vs {} {:.1}W → giảm {:.1}W",
                rec.bucket_label, freedom_w, meta.name, setup_w, saved_w
            ),
        );
        Some(rec)
    }

    pub fn process_tick(
        &mut self,
        raw: &RawSensorTick,
        snap: &LiveSnapshot,
        settings: &AppSettings,
        app_icons: &HashMap<String, String>,
        baseline_profile: &mut BaselineProfileState,
    ) -> TickAutomationOutput {
        let now_ms = if raw.ts > 0 { raw.ts } else { Local::now().timestamp_millis() };
        self.consume_idle_countdown_veto();
        let dt_sec = if self.last_tick_ts > 0 {
            ((now_ms - self.last_tick_ts) as f64 / 1000.0).clamp(0.2, 5.0)
        } else {
            1.0
        };
        self.last_tick_ts = now_ms;

        let today_dt = Local::now().date_naive();
        let today_key = today_dt.format("%Y-%m-%d").to_string();
        if self.stats_date_key != today_key {
            self.stats_date_key = today_key.clone();
            self.estimated_saved_wh_today = 0.0;
            self.afk_waste_wh_today = 0.0;
        }

        if !raw.active_power_plan.is_empty() {
            self.active_power_plan = raw.active_power_plan.clone();
        }
        if raw.current_refresh_hz >= 48 {
            self.current_refresh_hz = raw.current_refresh_hz;
        }
        if !raw.supported_refresh_rates.is_empty() {
            self.supported_refresh_rates = raw.supported_refresh_rates.clone();
        }

        let pa = &settings.power_automation;
        let base_mode = pa.active_mode.clone();

        // 1. Smart Auto-Boost for Games + Render/Creative + Fullscreen Video + Custom Pinned Apps
        // Anti-flicker hysteresis: require 5s continuous trigger before raising Hz; exit in 4s once
        // the game/app process actually closes, or hold 15s while it remains open in background (Alt-Tab/loading).
        let mut boost_transition: Option<BoostTransitionEvent> = None;
        if !self.calibrating && pa.auto_game_boost && base_mode != "freedom" {
            if let Some(reason) = detect_auto_boost_reason(raw, settings) {
                self.manual_override_clear_since_ts = None;
                if !self.manual_override_until_trigger_clears {
                    self.last_boost_trigger_ts = now_ms;
                    if let Some(app_key) = resolve_boost_app_key(raw, &reason) {
                        self.boost_trigger_app_key = Some(app_key);
                    }
                    let since = *self.boost_candidate_since_ts.get_or_insert(now_ms);
                    let reason_changed = self.boost_reason.as_deref() != Some(reason.as_str());
                    if !self.boost_active {
                        if now_ms - since >= BOOST_TRIGGER_SUSTAIN_MS
                            && (self.last_auto_mode_switch_ts == 0
                                || now_ms - self.last_auto_mode_switch_ts >= BOOST_REARM_COOLDOWN_MS)
                        {
                            self.boost_active = true;
                            self.boost_reason = Some(reason.clone());
                            self.last_auto_mode_switch_ts = now_ms;
                            let max_hz = resolve_mode_target_hz("freedom", &self.supported_refresh_rates);
                            let app_name = resolve_boost_app_name(raw, &reason);
                            self.apply_mode(
                                "freedom",
                                settings,
                                Some(&format!("Auto-Boost {max_hz}Hz ({reason})")),
                            );
                            boost_transition = Some(BoostTransitionEvent::Activated {
                                reason,
                                app_name,
                            });
                        }
                    } else if reason_changed {
                        self.boost_reason = Some(reason.clone());
                        self.add_log("mode", format!("Đang giữ Max Hz cho tác vụ: {reason}"));
                    }
                }
            } else {
                self.boost_candidate_since_ts = None;
                if self.manual_override_until_trigger_clears {
                    let clear_since = *self.manual_override_clear_since_ts.get_or_insert(now_ms);
                    if now_ms - clear_since >= 10_000 {
                        self.manual_override_until_trigger_clears = false;
                        self.manual_override_clear_since_ts = None;
                    }
                }
                if self.boost_active {
                    let still_running = is_boost_trigger_process_alive(
                        raw,
                        self.boost_trigger_app_key.as_deref(),
                        self.boost_reason.as_deref(),
                    );
                    let exit_grace_ms = if still_running {
                        BOOST_EXIT_STILL_RUNNING_MS
                    } else {
                        BOOST_EXIT_PROCESS_GONE_MS
                    };
                    if now_ms - self.last_boost_trigger_ts >= exit_grace_ms {
                        let prev_reason = self
                            .boost_reason
                            .take()
                            .unwrap_or_else(|| "Auto-Boost".into());
                        self.boost_active = false;
                        self.boost_trigger_app_key = None;
                        self.last_auto_mode_switch_ts = now_ms;
                        self.apply_mode(
                            &base_mode,
                            settings,
                            Some("Hoàn tất game/render/video · Trả về chế độ tiết kiệm"),
                        );
                        boost_transition = Some(BoostTransitionEvent::Deactivated {
                            prev_reason,
                            returned_mode: base_mode.clone(),
                        });
                    }
                }
            }
        } else {
            if self.boost_active && (!pa.auto_game_boost || base_mode == "freedom") {
                self.boost_active = false;
                self.boost_reason = None;
                self.boost_trigger_app_key = None;
                self.boost_candidate_since_ts = None;
            }
            if !pa.auto_game_boost || base_mode == "freedom" {
                self.manual_override_until_trigger_clears = false;
                self.manual_override_clear_since_ts = None;
            }
        }

        let effective_mode = if self.boost_active {
            "freedom".to_string()
        } else {
            base_mode.clone()
        };
        let eff_meta = get_mode_meta(&effective_mode);

        // Evaluate Plan v2 Smart Display Keep-Awake & Staged Power Idle FSM first so
        // `freeze_blocked_app_keys` protects active/ambiguous Render & AI workloads in Section 3,
        // while keeping Auto-Boost completely independent of Display Idle (AC-07).
        let profile = crate::idle_policy::resolve_effective_profile(
            pa, &raw.foreground_app_key, &raw.apps, raw.gpu_video_encode_pct,
        ).config;
        let wake_priority = pa.idle_policy.enabled && profile.shutdown_enabled
            && (self.editing_wake_schedule || self.ctl.scheduled_wake_takes_priority());
        if self.wake_had_priority && !wake_priority {
            self.close_idle_countdown();
            self.idle_engine.reset_after_wake_schedule_change(now_ms);
            self.ctl.revoke_update_check();
        }
        self.wake_had_priority = wake_priority;
        let idle_out = if wake_priority {
            self.idle_engine.tick_with_wake_priority(raw, pa, now_ms)
        } else {
            self.idle_engine.tick(raw, pa, now_ms)
        };
        let countdown_action = idle_out.status.pending_countdown.as_ref().map(|pending| pending.action.as_str());
        let dispatching = idle_out.actions.iter().any(|action| matches!(action, IdleAction::TriggerSleep | IdleAction::TriggerShutdownNonForced));
        let new_countdown = idle_out.actions.iter().any(|action| matches!(action, IdleAction::NotifyCountdown { .. }));
        let veto_during_reconcile = self.reconcile_idle_countdown(countdown_action, dispatching, new_countdown);
        self.configure_orca_power(&pa.idle_policy);
        let freeze_blocked: HashSet<String> = idle_out
            .freeze_blocked_app_keys
            .iter()
            .map(|k| k.to_lowercase())
            .collect();

        // If an app already frozen by Auto-Saver enters `freeze_blocked`, unfreeze it immediately.
        let frozen_to_unblock: Vec<(String, String)> = self
            .frozen_apps
            .iter()
            .filter(|(k, _)| freeze_blocked.contains(*k))
            .map(|(k, info)| (k.clone(), info.name.clone()))
            .collect();
        for (k, name) in frozen_to_unblock {
            self.mitigate_app(&k, "restore", 0.0, &name);
        }

        // 2. Auto-resume mitigated app immediately if brought to foreground
        let fg_low = snap.foreground_app_key.to_lowercase();
        if !fg_low.is_empty()
            && (self.frozen_apps.contains_key(&fg_low) || self.throttled_apps.contains_key(&fg_low))
        {
            self.mitigate_app(&fg_low, "restore", 0.0, &fg_low);
        }

        // 3. Background Power Vampire detection & automatic mitigation
        let threshold_w = eff_meta.vampire_threshold_w.unwrap_or(14.0);
        let mut seen_now: HashSet<String> = HashSet::new();
        let dim = days_in_month(today_dt.year(), today_dt.month());
        let daily_hrs = settings.assumed_daily_hours_for_forecast.max(4.0);

        for app in &snap.apps {
            let k = app.app_key.to_lowercase();
            if app.is_foreground {
                self.waste_track.remove(&k);
                continue;
            }
            if app.watts >= 6.0 || self.throttled_apps.contains_key(&k) || self.frozen_apps.contains_key(&k) {
                seen_now.insert(k.clone());
                let icon = app_icons
                    .get(&app.app_key)
                    .cloned()
                    .or_else(|| app.icon_base64.clone());
                self.waste_track
                    .entry(k)
                    .and_modify(|e| {
                        e.last_seen_ts = now_ms;
                        e.last_watts = app.watts;
                        e.name = app.name.clone();
                        if e.icon_base64.is_none() {
                            e.icon_base64 = icon.clone();
                        }
                    })
                    .or_insert(WasteEntry {
                        first_seen_ts: now_ms,
                        last_seen_ts: now_ms,
                        last_watts: app.watts,
                        name: app.name.clone(),
                        exe_name: app.exe_name.clone(),
                        icon_base64: icon,
                    });
            }
        }

        for (fk, finfo) in &self.frozen_apps {
            seen_now.insert(fk.clone());
            self.waste_track.entry(fk.clone()).or_insert(WasteEntry {
                first_seen_ts: now_ms - 30_000,
                last_seen_ts: now_ms,
                last_watts: 0.0,
                name: finfo.name.clone(),
                exe_name: format!("{fk}.exe"),
                icon_base64: app_icons.get(fk).cloned(),
            });
        }

        self.waste_track.retain(|k, v| {
            seen_now.contains(k) || now_ms - v.last_seen_ts <= 12_000 || self.frozen_apps.contains_key(k)
        });

        let mut detected_waste: Vec<DetectedWasteApp> = Vec::new();
        let mut to_mitigate: Vec<(String, String, f64, String)> = Vec::new();

        for (k, v) in &self.waste_track {
            let sustained_sec = ((now_ms - v.first_seen_ts) / 1000).max(1) as u64;
            let prot = is_app_protected(k, &pa.protected_app_keys);
            let mitigation = if self.frozen_apps.contains_key(k) {
                "frozen"
            } else if self.throttled_apps.contains_key(k) {
                "eco"
            } else {
                "none"
            };
            let display_w = if mitigation == "frozen" {
                self.frozen_apps
                    .get(k)
                    .map(|f| f.baseline_watts)
                    .unwrap_or(v.last_watts)
            } else {
                v.last_watts
            };
            detected_waste.push(DetectedWasteApp {
                app_key: k.clone(),
                name: v.name.clone(),
                exe_name: v.exe_name.clone(),
                live_watts: (v.last_watts * 10.0).round() / 10.0,
                monthly_vnd_impact: estimate_monthly_vnd_for_watts(
                    display_w,
                    daily_hrs,
                    snap.month_kwh,
                    settings,
                    dim,
                )
                .round(),
                sustained_sec,
                mitigation: mitigation.into(),
                is_protected: prot,
                icon_base64: v.icon_base64.clone(),
            });

            if pa.auto_saver_enabled
                && eff_meta.vampire_threshold_w.is_some()
                && !prot
                && mitigation == "none"
                && v.last_watts >= threshold_w
                && sustained_sec >= 22
            {
                let act = if effective_mode == "ultra" || pa.auto_saver_action == "freeze" {
                    "freeze"
                } else {
                    "eco"
                };
                // AC-10: NEVER freeze active or 120s-cooldown Render / AI workloads!
                if act == "freeze" && freeze_blocked.contains(k) {
                    continue;
                }
                to_mitigate.push((k.clone(), act.into(), v.last_watts, v.name.clone()));
            }
        }
        detected_waste.sort_by(|a, b| {
            b.monthly_vnd_impact
                .partial_cmp(&a.monthly_vnd_impact)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        for (k, act, w, name) in to_mitigate {
            let affected = self.mitigate_app(&k, &act, w, &name);
            if settings.budget.notify_enabled && settings.budget.notify_waste_vampire {
                self.trigger_repeating_alert(
                    &format!("vampire:{k}"),
                    if affected == 0 {
                        "Chưa thể giảm tải ứng dụng"
                    } else if act == "freeze" {
                        "Đã tạm dừng ứng dụng nền"
                    } else {
                        "Đã bật EcoQoS cho ứng dụng"
                    },
                    &format!("Ước tính {w:.1} W · {name}").replacen('.', ",", 1),
                    "warning",
                    now_ms,
                    settings,
                    &effective_mode,
                );
            }
        }

        // 4. AFK Waste + Plan v2 Smart Display Keep-Awake & Staged Power Idle Dispatch
        let require_native_keep_awake = idle_out.keep_awake_required && !pa.idle_policy.dry_run;
        if require_native_keep_awake != self.last_keep_awake_set {
            self.ctl.set_display_keep_awake(require_native_keep_awake);
            self.last_keep_awake_set = require_native_keep_awake;
        }
        for msg in idle_out.log_messages {
            self.add_log("display", msg);
        }
        let mut transition_interrupted = false;
        let system_keep_awake_active = self.sync_system_keep_awake(raw, &pa.idle_policy);
        let mut waiting_for_update_check = false;
        let mut system_blocker = None;
        let mut timer_progress = self.ctl.sleep_shutdown_progress();
        if timer_progress == TimerProgress::Inactive {
            self.idle_sleep_veto_pending_cleanup = false;
        }
        let owns_power_transition = self.sleep_timer_profile.is_some() || timer_progress != TimerProgress::Inactive;
        let workload_confirmed = self.ctl.shutdown_workload_confirmed(raw);
        let shutdown_protected = !workload_confirmed || self.calibrating || !idle_out.status.system_blockers.is_empty()
            || !idle_out.status.display_blockers.is_empty();
        if owns_power_transition {
            let mut timer_committed = false;
            let cancel = if timer_progress == TimerProgress::Inactive {
                None
            } else if self.sleep_timer_profile.as_ref().is_none_or(|(saved_profile, saved_policy)| {
                saved_profile != &profile || saved_policy != &pa.idle_policy
            }) {
                Some(TimerCancel::Settings)
            } else if wake_priority || self.ctl.scheduled_wake_takes_priority() {
                Some(TimerCancel::WakePriority)
            } else if shutdown_protected || system_keep_awake_active || self.ctl.has_system_power_hold() {
                Some(TimerCancel::Protection)
            } else {
                None
            };
            if let Some(reason) = cancel {
                self.ctl.cancel_sleep_shutdown_timer(reason);
                timer_progress = TimerProgress::Inactive;
            }

            match timer_progress {
                TimerProgress::Grace { id, remaining_sec } if self.sleep_timer_notice != Some(id) => {
                    self.sleep_timer_notice = Some(id);
                    self.ctl.send_power_countdown_toast("sleep_shutdown", remaining_sec.min(GRACE_SEC),
                        "Đã thức theo hẹn giờ · Có thể hủy tắt máy", Some(id));
                }
                TimerProgress::Ready { id, resumed_utc_ms } => {
                    if self.sleep_timer_notice != Some(id) || raw.ts < resumed_utc_ms
                        || !self.ctl.can_dispatch_idle_power(raw)
                    {
                        self.ctl.cancel_sleep_shutdown_timer(TimerCancel::Protection);
                    } else {
                        match self.ctl.preflight_shutdown(&mut |commit_allowed| {
                            self.ctl.dispatch_sleep_shutdown(id, raw, commit_allowed)
                        }) {
                            Ok(DispatchResult::Requested) => {
                                timer_committed = true;
                                self.add_log("display", "Windows đã nhận yêu cầu tắt máy sau Ngủ S3".into());
                            }
                            Ok(DispatchResult::Revoked) => {
                                self.ctl.cancel_sleep_shutdown_timer(TimerCancel::Protection);
                            }
                            Ok(DispatchResult::Failed) => {}
                            Err(UpdateInstallationCheck::Checking) => waiting_for_update_check = true,
                            Err(UpdateInstallationCheck::Busy) => {
                                self.ctl.cancel_sleep_shutdown_timer(TimerCancel::WindowsUpdate);
                            }
                            Err(_) => {
                                self.ctl.cancel_sleep_shutdown_timer(TimerCancel::WindowsUpdateUnknown);
                            }
                        }
                    }
                }
                _ => {}
            }
            if self.ctl.sleep_shutdown_progress() == TimerProgress::Inactive {
                self.sleep_timer_profile = None;
                self.sleep_timer_notice = None;
                transition_interrupted = !timer_committed;
            }
        }
        for action in idle_out.actions {
            if veto_during_reconcile && matches!(&action, IdleAction::TriggerSleep | IdleAction::TriggerShutdownNonForced | IdleAction::NotifyCountdown { .. }) { continue; }
            if owns_power_transition && matches!(&action,
                IdleAction::TriggerSleep | IdleAction::TriggerShutdownNonForced | IdleAction::NotifyCountdown { .. })
            {
                continue;
            }
            if matches!(action, IdleAction::TriggerMonitorOff | IdleAction::TriggerSleep | IdleAction::TriggerShutdownNonForced)
                && (pa.idle_policy.dry_run || !self.ctl.can_dispatch_idle_power(raw))
            {
                transition_interrupted = true;
                break;
            }
            match action {
                IdleAction::None => {}
                IdleAction::TriggerMonitorOff => {
                    transition_interrupted = !self.trigger_monitor_off();
                }
                action @ (IdleAction::TriggerSleep | IdleAction::TriggerShutdownNonForced) => {
                    if action == IdleAction::TriggerShutdownNonForced && !workload_confirmed {
                        system_blocker = Some(("shutdown_workload_unknown", "Chưa xác nhận được tác vụ đang chạy"));
                        transition_interrupted = true;
                        break;
                    }
                    if action == IdleAction::TriggerShutdownNonForced && self.ctl.scheduled_wake_takes_priority() {
                        system_blocker = Some(("scheduled_wake", "Đang ưu tiên lịch đánh thức"));
                        transition_interrupted = true;
                        break;
                    }
                    if system_keep_awake_active || self.ctl.has_system_power_hold() {
                        system_blocker = Some((
                            "system_power_hold",
                            "Đang giữ máy hoạt động cho tác vụ nền",
                        ));
                        transition_interrupted = true;
                        break;
                    }

                    let direct_shutdown = (action == IdleAction::TriggerShutdownNonForced).then(|| {
                        let generation = self.generation_for_action("shutdown");
                        self.ctl.preflight_shutdown(&mut |commit_allowed| {
                            self.ctl.dispatch_idle_shutdown(raw, &|| {
                                // The controller invokes this at the last dispatch boundary,
                                // after workload, wake, epoch and WUA evidence checks.
                                commit_allowed() && generation.is_some_and(|id| self.idle_countdown_gate.commit(id))
                            })
                        })
                    });
                    let update_status = match direct_shutdown {
                        Some(Ok(_)) => UpdateInstallationCheck::Clear,
                        Some(Err(status)) => status,
                        None => self.ctl.poll_update_installation(),
                    };
                    match update_status {
                        UpdateInstallationCheck::Checking => {
                            self.idle_engine.wait_for_system_power_check();
                            waiting_for_update_check = true;
                            break;
                        }
                        UpdateInstallationCheck::Busy => {
                            system_blocker = Some((
                                "windows_update",
                                "Windows Update đang cài đặt hoặc gỡ bản cập nhật",
                            ));
                        }
                        UpdateInstallationCheck::Unavailable => {
                            system_blocker = Some((
                                "windows_update_unavailable",
                                "Chưa xác nhận được trạng thái cài đặt của Windows Update",
                            ));
                        }
                        UpdateInstallationCheck::Clear => {}
                    }

                    if system_blocker.is_some() {
                        transition_interrupted = true;
                        break;
                    }
                    if let Some(result) = direct_shutdown {
                        transition_interrupted = result != Ok(DispatchResult::Requested);
                        if !transition_interrupted {
                            self.add_log("display", "Đã gửi yêu cầu Tắt máy tự động".into());
                        } else if self.ctl.scheduled_wake_takes_priority() {
                            system_blocker = Some(("scheduled_wake", "Đang ưu tiên lịch đánh thức"));
                        }
                        break;
                    }
                    if !self.ctl.can_dispatch_idle_power(raw) {
                        transition_interrupted = true;
                        break;
                    }
                    if self.ctl.has_system_power_hold() {
                        system_blocker = Some((
                            "system_power_hold",
                            "Đang giữ máy hoạt động cho tác vụ nền",
                        ));
                        transition_interrupted = true;
                        break;
                    }

                    let Some(generation) = self.generation_for_action("sleep") else {
                        transition_interrupted = true;
                        break;
                    };
                    // Keep the old countdown cancellable through scheduler/timer
                    // preflight and until the native worker's actual sleep handoff.
                    let start = if profile.shutdown_enabled && !shutdown_protected
                        && idle_out.status.sleep_to_shutdown_capability.supported
                        && !wake_priority && !self.ctl.scheduled_wake_takes_priority()
                    {
                        self.ctl.start_sleep_shutdown_timer(raw, profile.shutdown_after_min, self.idle_countdown_gate.clone(), generation)
                    } else {
                        StartResult::OrdinarySleep
                    };
                    let (requested, log) = match start {
                        StartResult::Queued => {
                            self.idle_sleep_handoff = true;
                            self.sleep_timer_profile = Some((profile.clone(), pa.idle_policy.clone()));
                            (true, "Đã đặt hẹn giờ và đang yêu cầu Ngủ tự động")
                        }
                        StartResult::OrdinarySleep => (
                            self.ctl.can_dispatch_idle_power(raw) && !self.ctl.has_system_power_hold()
                                && self.idle_countdown_gate.commit(generation) && self.ctl.trigger_sleep(),
                            "Đã gửi yêu cầu Ngủ tự động",
                        ),
                        StartResult::Cancelled => (false, ""),
                    };
                    transition_interrupted = !requested;
                    if requested {
                        self.add_log("display", log.into());
                    }
                }
                IdleAction::NotifyCountdown {
                    action: cd_act,
                    remaining_sec,
                    headline,
                } => {
                    if !pa.idle_policy.dry_run {
                        self.ctl
                            .send_power_countdown_toast(&cd_act, remaining_sec, &headline, self.generation_for_action(&cd_act));
                    }
                }
            }
        }
        let mut veto_applied = self.consume_idle_countdown_veto() || veto_during_reconcile;
        if transition_interrupted || (!waiting_for_update_check && idle_out.status.pending_countdown.is_none() && !self.idle_sleep_handoff_live()) {
            veto_applied |= self.close_idle_countdown();
        }
        if veto_applied { waiting_for_update_check = false; }
        if !waiting_for_update_check {
            self.ctl.revoke_update_check();
        }
        let mut idle_status = if veto_applied {
            self.idle_engine.diagnostic_snapshot(raw, pa, now_ms)
        } else if transition_interrupted {
            if self.idle_sleep_veto_pending_cleanup {
                self.idle_engine.reset_after_wake_schedule_change(now_ms);
            } else {
                self.idle_engine.abort_power_transition(now_ms);
            }
            let reason = system_blocker.map_or(
                "Không thể xác nhận hành động nguồn",
                |(_, reason)| reason,
            );
            self.add_log("display", format!("Đã đặt lại bộ đếm. {reason}"));
            let mut status = self.idle_engine.diagnostic_snapshot(raw, pa, now_ms);
            if let Some((kind, reason)) = system_blocker {
                status.system_blockers.push(crate::types::IdleBlockerItem {
                    kind: kind.into(),
                    app_key: None,
                    label_vi: reason.into(),
                    detail_vi: "Đã hoãn hành động nguồn tự động".into(),
                });
            }
            status
        } else if waiting_for_update_check {
            let mut status = self.idle_engine.diagnostic_snapshot(raw, pa, now_ms);
            status.status_headline_vi = "Đang kiểm tra trạng thái cài đặt của Windows Update".into();
            status
        } else {
            idle_out.status
        };
        idle_status.system_keep_awake_active = system_keep_awake_active;
        idle_status.orca_power_status = self.ctl.orca_power_status();
        if idle_status.pending_countdown.is_none() && !self.idle_sleep_handoff_live() && self.close_idle_countdown() {
            idle_status = self.idle_engine.diagnostic_snapshot(raw, pa, now_ms);
            idle_status.system_keep_awake_active = system_keep_awake_active;
            idle_status.orca_power_status = self.ctl.orca_power_status();
        }
        self.attach_idle_countdown_generation(&mut idle_status);
        self.attach_sleep_timer_status(&mut idle_status);
        if wake_priority && profile.shutdown_enabled {
            idle_status.system_blockers.push(crate::types::IdleBlockerItem {
                kind: "scheduled_wake".into(),
                app_key: None,
                label_vi: "Đang ưu tiên lịch đánh thức".into(),
                detail_vi: "Tạm dừng tắt máy tự động khi có lịch hoặc chưa xác nhận được trạng thái lịch.".into(),
            });
        }
        self.monitor_turned_off_for_idle = !transition_interrupted && idle_out.is_monitor_off_for_idle;
        self.ctl.sync_notifications(
            settings.budget.notify_enabled,
            !pa.idle_policy.dry_run && (idle_status.pending_countdown.is_some()
                || idle_status.sleep_shutdown_timer.as_ref().is_some_and(|timer| timer.can_cancel)),
        );
        if raw.idle_sec >= 180.0
            && !self.monitor_turned_off_for_idle
            && !idle_out.keep_awake_required
            && snap.display_watts > 5.0
        {
            self.afk_waste_wh_today += (snap.wall_watts * dt_sec) / 3600.0;
        }

        // 5. Real Workload-Normalized Counterfactual Savings + Baseline Learning
        if !self.monitor_turned_off_for_idle && snap.display_watts > 5.0 {
            self.expected_monitor_on_watts = snap.display_watts;
        }
        let max_hz = self
            .supported_refresh_rates
            .iter()
            .copied()
            .max()
            .unwrap_or(self.current_refresh_hz.max(60));

        let bucket_now = classify_workload_bucket(
            raw.cpu_util_pct,
            raw.gpu_util_pct,
            raw.user_active,
            Some(&snap.foreground_app_key),
        );
        let sample = TelemetryPoint {
            wall_watts: snap.wall_watts,
            cpu_watts: snap.cpu_watts,
            gpu_watts: snap.gpu_watts,
            display_watts: snap.display_watts,
            cpu_util_pct: raw.cpu_util_pct,
            gpu_util_pct: raw.gpu_util_pct,
            ts: now_ms,
        };

        if self.calibrating {
            self.calib_bucket_id = bucket_now.into();
            if let Some(fg_app) = snap.apps.iter().find(|a| a.is_foreground) {
                self.calib_app_key = fg_app.app_key.clone();
                self.calib_app_name = fg_app.name.clone();
            }
            if self.calibration_phase == 1 {
                self.calib_freedom_watts.push(snap.wall_watts);
                self.calib_freedom_hz = self.current_refresh_hz;
                observe_baseline_sample(baseline_profile, bucket_now, Some(&snap.foreground_app_key), sample);
            } else if self.calibration_phase == 2 {
                self.calib_setup_watts.push(snap.wall_watts);
                self.calib_setup_hz = self.current_refresh_hz;
                observe_setup_sample(baseline_profile, bucket_now, sample);
            }
        } else {
            let is_clean_baseline = effective_mode == "freedom"
                && self.current_refresh_hz + 5 >= max_hz
                && !self.monitor_turned_off_for_idle
                && self.frozen_apps.is_empty()
                && self.throttled_apps.is_empty()
                && snap.display_watts > 5.0;
            if is_clean_baseline {
                // When Auto-Boost is active because of a background game/render, never tag
                // an unrelated foreground desktop app (e.g. ChatGPT/Antigravity) with the game's wattage.
                let baseline_app_key = if self.boost_active {
                    self.boost_trigger_app_key
                        .as_deref()
                        .filter(|k| k.eq_ignore_ascii_case(&snap.foreground_app_key))
                } else {
                    Some(snap.foreground_app_key.as_str())
                };
                observe_baseline_sample(baseline_profile, bucket_now, baseline_app_key, sample);
            } else if effective_mode != "freedom"
                && !self.monitor_turned_off_for_idle
                && snap.display_watts > 5.0
            {
                observe_setup_sample(baseline_profile, bucket_now, sample);
            }
        }

        let live_w_map: HashMap<String, f64> = snap
            .apps
            .iter()
            .map(|a| (a.app_key.to_lowercase(), a.watts))
            .collect();
        let mut mitigated_inputs = Vec::new();
        for (k, info) in &self.frozen_apps {
            mitigated_inputs.push(MitigatedAppDeltaInput {
                pre_watts: info.baseline_watts,
                live_watts: *live_w_map.get(k).unwrap_or(&0.0),
            });
        }
        for (k, info) in &self.throttled_apps {
            mitigated_inputs.push(MitigatedAppDeltaInput {
                pre_watts: info.baseline_watts,
                live_watts: *live_w_map
                    .get(k)
                    .unwrap_or(&(info.baseline_watts * 0.72)),
            });
        }

        let raw_eval = evaluate_tick_savings(&SavingsEvalInput {
            actual_wall_watts: snap.wall_watts,
            cpu_watts: snap.cpu_watts,
            display_watts: snap.display_watts,
            cpu_util_pct: raw.cpu_util_pct,
            gpu_util_pct: raw.gpu_util_pct,
            user_active: raw.user_active,
            foreground_app_key: Some(&snap.foreground_app_key),
            psu_efficiency: snap.psu_efficiency,
            effective_mode: if self.calibrating {
                "freedom"
            } else {
                &effective_mode
            },
            active_power_plan: &self.active_power_plan,
            current_refresh_hz: self.current_refresh_hz,
            max_refresh_hz: max_hz,
            monitor_off_by_saver: self.monitor_turned_off_for_idle,
            expected_monitor_on_watts: self.expected_monitor_on_watts,
            mitigated_apps: &mitigated_inputs,
            profile: baseline_profile,
        });

        if raw_eval.saved_watts_total <= 0.05 {
            self.smoothed_saved_w = 0.0;
        } else if self.smoothed_saved_w <= 0.05 {
            self.smoothed_saved_w = raw_eval.saved_watts_total;
        } else {
            self.smoothed_saved_w = self.smoothed_saved_w * 0.65 + raw_eval.saved_watts_total * 0.35;
        }
        let scale = if raw_eval.saved_watts_total > 0.05 {
            self.smoothed_saved_w / raw_eval.saved_watts_total
        } else {
            0.0
        };
        let r1 = |v: f64| (v * 10.0).round() / 10.0;
        let savings_eval = TickSavingsEvaluation {
            bucket_id: raw_eval.bucket_id,
            bucket_label: raw_eval.bucket_label,
            calibration_source: raw_eval.calibration_source,
            baseline_wall_watts: r1(snap.wall_watts + self.smoothed_saved_w),
            saved_watts_total: r1(self.smoothed_saved_w),
            mode_and_hz_watts: r1(raw_eval.mode_and_hz_watts * scale),
            app_mitigation_watts: r1(raw_eval.app_mitigation_watts * scale),
            monitor_off_watts: r1(raw_eval.monitor_off_watts * scale),
        };
        self.estimated_saved_wh_today += (savings_eval.saved_watts_total * dt_sec) / 3600.0;

        // 6. Budget caps + repeating alerts with permanent Dismiss
        let budget = compute_budget_progress(
            snap.month_kwh,
            snap.month_cost_vnd,
            snap.today_kwh,
            snap.today_cost_vnd,
            snap.today_active_sec,
            settings,
            today_dt,
        );
        let auto_switched_mode =
            self.evaluate_budget_alerts(&budget, settings, &today_key, now_ms, &effective_mode);

        // Re-remind test-alert if undismissed
        if let Some(test_item) = self.active_alerts.get_mut("test-alert") {
            if settings.budget.notify_enabled && now_ms >= test_item.next_remind_ts {
                let iv = get_alert_reminder_interval_min(&effective_mode, "warning");
                test_item.reminder_interval_min = iv;
                test_item.last_sent_ts = now_ms;
                test_item.next_remind_ts = now_ms + (iv as i64) * 60_000;
                test_item.send_count += 1;
                test_item.body = format!("Mình sẽ nhắc lại sau {iv} phút.");
                self.ctl.send_toast(test_item, &effective_mode);
            }
        }

        let rate = if snap.current_rate_vnd_per_kwh > 0.0 {
            snap.current_rate_vnd_per_kwh
        } else {
            2500.0
        };

        TickAutomationOutput {
            automation: AutomationLiveState {
                active_mode: base_mode,
                effective_mode,
                game_boost_active: self.boost_active,
                boost_reason: self.boost_reason.clone(),
                hud_scene: None,
                hud_scene_app_name: None,
                hud_preview_id: None,
                active_power_plan: self.active_power_plan.clone(),
                current_refresh_hz: self.current_refresh_hz,
                supported_refresh_rates: self.supported_refresh_rates.clone(),
                throttled_app_keys: self.throttled_apps.keys().cloned().collect(),
                frozen_app_keys: self.frozen_apps.keys().cloned().collect(),
                detected_waste_apps: detected_waste.into_iter().take(8).collect(),
                active_alerts: self.active_alerts.values().cloned().collect(),
                estimated_saved_wh_today: r1(self.estimated_saved_wh_today),
                estimated_saved_vnd_today: ((self.estimated_saved_wh_today / 1000.0) * rate).round(),
                afk_waste_wh_today: r1(self.afk_waste_wh_today),
                afk_waste_vnd_today: ((self.afk_waste_wh_today / 1000.0) * rate).round(),
                recent_logs: self.recent_logs.iter().take(10).cloned().collect(),
                idle_status: Some(idle_status),
            },
            budget,
            savings_eval,
            dt_sec,
            calibrating: self.calibrating,
            calibration_step_label: if self.calibration_step_label.is_empty() {
                None
            } else {
                Some(self.calibration_step_label.clone())
            },
            auto_switched_mode,
            boost_transition,
        }
    }

    fn is_alert_dismissed(&self, id: &str, settings: &AppSettings) -> bool {
        self.dismissed_runtime.contains(id)
            || settings
                .budget
                .dismissed_alert_ids
                .iter()
                .any(|d| d == id)
    }

    fn trigger_repeating_alert(
        &mut self,
        id: &str,
        title: &str,
        body: &str,
        severity: &str,
        now_ms: i64,
        settings: &AppSettings,
        effective_mode: &str,
    ) {
        if !settings.budget.notify_enabled || self.is_alert_dismissed(id, settings) {
            self.active_alerts.remove(id);
            return;
        }
        let interval_min = get_alert_reminder_interval_min(effective_mode, severity);
        let interval_ms = (interval_min as i64) * 60_000;
        if let Some(ex) = self.active_alerts.get_mut(id) {
            ex.title = title.into();
            ex.body = body.into();
            ex.severity = severity.into();
            ex.reminder_interval_min = interval_min;
            if now_ms < ex.next_remind_ts {
                return;
            }
            ex.last_sent_ts = now_ms;
            ex.next_remind_ts = now_ms + interval_ms;
            ex.send_count += 1;
            self.ctl.send_toast(ex, effective_mode);
            return;
        }

        self.active_alerts.insert(
            id.into(),
            ActiveAlertItem {
                id: id.into(),
                title: title.into(),
                body: body.into(),
                severity: severity.into(),
                reminder_interval_min: interval_min,
                last_sent_ts: now_ms,
                next_remind_ts: now_ms + interval_ms,
                send_count: 1,
            },
        );
        self.ctl.send_toast(&self.active_alerts[id], effective_mode);
        self.add_log("budget", format!("{title} (nhắc lại mỗi {interval_min}p nếu chưa Dismiss)"));
    }

    fn evaluate_budget_alerts(
        &mut self,
        b: &BudgetProgressSummary,
        settings: &AppSettings,
        today_key: &str,
        now_ms: i64,
        effective_mode: &str,
    ) -> Option<String> {
        let cfg = &settings.budget;
        if !cfg.enabled {
            return None;
        }
        let mut auto_mode: Option<String> = None;

        if cfg.notify_daily100 && b.today_pct >= 100.0 {
            if self.active_alerts.remove("daily80").is_some() {
                self.ctl.withdraw_toast("daily80");
            }
            self.trigger_repeating_alert(
                "daily100",
                "Đã chạm hạn mức điện ngày",
                &format!(
                    "{:.0} ₫ / {:.0} ₫ · {:.2} kWh",
                    b.today_spent_vnd, b.daily_cap_vnd, b.today_spent_kwh
                ).replace('.', ","),
                "critical",
                now_ms,
                settings,
                effective_mode,
            );
            let eco_key = format!("autoeco:{today_key}");
            if cfg.auto_eco_on_daily_cap
                && !self.one_shot_action_keys.contains(&eco_key)
                && settings.power_automation.active_mode != "eco"
                && settings.power_automation.active_mode != "ultra"
            {
                self.one_shot_action_keys.insert(eco_key);
                self.apply_mode("eco", settings, Some("Vượt 100% hạn mức ngày"));
                auto_mode = Some("eco".into());
            }
        } else if cfg.notify_daily80 && b.today_pct >= 80.0 {
            self.trigger_repeating_alert(
                "daily80",
                "Đã dùng 80% hạn mức ngày",
                &format!(
                    "Hôm nay · {:.0} ₫ / {:.0} ₫",
                    b.today_spent_vnd, b.daily_cap_vnd
                ),
                "warning",
                now_ms,
                settings,
                effective_mode,
            );
        }

        if cfg.daily_time_cap_enabled && cfg.notify_time_cap && b.today_time_pct >= 100.0 {
            self.trigger_repeating_alert(
                "time100",
                "Đã hết giờ dùng máy hôm nay",
                &format!(
                    "Đã dùng {:.1} giờ / {:.1} giờ",
                    b.today_active_sec / 3600.0,
                    cfg.daily_time_cap_hours
                ).replace('.', ","),
                "critical",
                now_ms,
                settings,
                effective_mode,
            );
        }

        if cfg.notify_monthly_and_tier && b.month_pct >= 80.0 {
            // Dismissing the early warning must never mute the later critical alert.
            let at_limit = b.month_pct >= 100.0;
            let stale = if at_limit { "month80" } else { "month100" };
            if self.active_alerts.remove(stale).is_some() {
                self.ctl.withdraw_toast(stale);
            }
            self.trigger_repeating_alert(
                if at_limit { "month100" } else { "month80" },
                if at_limit {
                    "Đã chạm hạn mức điện tháng"
                } else {
                    "Đã dùng 80% hạn mức tháng"
                },
                &format!(
                    "Tháng này · {:.0} ₫ / {:.0} ₫",
                    b.month_spent_vnd, b.monthly_goal_vnd
                ),
                if at_limit { "critical" } else { "warning" },
                now_ms,
                settings,
                effective_mode,
            );
        }

        if cfg.notify_monthly_and_tier {
            if let (Some(ref next_lbl), Some(kwh_left)) = (&b.next_tier_label, b.kwh_to_next_tier) {
                if kwh_left <= 10.0 {
                    self.trigger_repeating_alert(
                        "tier-jump",
                        "Sắp tăng bậc giá điện",
                        &format!("Còn {kwh_left:.1} kWh đến {next_lbl}").replacen('.', ",", 1),
                        "warning",
                        now_ms,
                        settings,
                        effective_mode,
                    );
                }
            }
        }

        auto_mode
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::AppLiveMetric;

    #[test]
    fn auto_boost_triggers_for_game_render_and_fullscreen_video_in_balanced_mode() {
        let mut settings = AppSettings::default();
        settings.power_automation.active_mode = "balanced".into();
        settings.power_automation.auto_game_boost = true;
        settings.power_automation.auto_boost_render = true;
        settings.power_automation.auto_boost_video = true;

        // 1. Game
        let mut tick = RawSensorTick::default();
        tick.foreground_app_key = "zenless-zone-zero".into();
        tick.gpu_util_pct = 35.0;
        assert_eq!(detect_auto_boost_reason(&tick, &settings).as_deref(), Some("Game"));

        // 2. Render app (Blender)
        let mut tick2 = RawSensorTick::default();
        tick2.foreground_app_key = "blender".into();
        tick2.apps.push(AppLiveMetric {
            app_key: "blender".into(),
            name: "Blender".into(),
            exe_name: "blender.exe".into(),
            watts: 42.0,
            is_foreground: true,
            ..Default::default()
        });
        assert_eq!(
            detect_auto_boost_reason(&tick2, &settings).as_deref(),
            Some("Render / Sáng tạo")
        );

        // 3. Fullscreen Browser Video (Video Decode >= 10%)
        let mut tick3 = RawSensorTick::default();
        tick3.foreground_app_key = "chrome".into();
        tick3.is_fullscreen_app = true;
        tick3.gpu_video_decode_pct = 18.0;
        assert_eq!(
            detect_auto_boost_reason(&tick3, &settings).as_deref(),
            Some("Video toàn màn hình")
        );

        // 4. Plain desktop browsing OR generic CPU spike (compiler/antivirus/browser) -> NO boost (never blink monitor Hz!)
        let mut tick4 = RawSensorTick::default();
        tick4.foreground_app_key = "chrome".into();
        tick4.is_fullscreen_app = false;
        tick4.cpu_util_pct = 92.0;
        tick4.gpu_util_pct = 8.0;
        assert!(detect_auto_boost_reason(&tick4, &settings).is_none());
    }

    struct StubController;
    impl SystemController for StubController {
        fn set_power_plan(&self, _plan: &str) -> bool {
            true
        }
        fn set_refresh_rate(&self, hz: u32) -> Option<u32> {
            Some(hz)
        }
        fn set_app_eco(&self, _app_key: &str, _enable: bool) -> usize {
            1
        }
        fn set_app_freeze(&self, _app_key: &str, _freeze: bool) -> usize {
            1
        }
        fn trigger_monitor_off(&self) -> bool {
            true
        }
        fn trigger_sleep(&self) -> bool {
            true
        }
        fn trigger_shutdown_nonforced(&self) -> bool {
            true
        }
        fn send_toast(&self, _: &ActiveAlertItem, _: &str) {}
    }

    #[test]
    fn monthly_limit_bypasses_early_warning_repeat_and_dismissal() {
        for dismissed in [false, true] {
            let mut engine = PowerAutomationEngine::new(Box::new(StubController));
            let mut settings = AppSettings::default();
            settings.budget.enabled = true;
            settings.budget.notify_enabled = true;
            settings.budget.notify_monthly_and_tier = true;
            let mut budget = BudgetProgressSummary { month_pct: 80., ..Default::default() };
            engine.evaluate_budget_alerts(&budget, &settings, "day", 1000, "eco");
            assert_eq!(engine.active_alerts["month80"].severity, "warning");
            if dismissed {
                engine.dismiss_alert("month80");
                settings.budget.dismissed_alert_ids.push("month80".into());
            }
            budget.month_pct = 100.;
            engine.evaluate_budget_alerts(&budget, &settings, "day", 2000, "eco");
            engine.evaluate_budget_alerts(&budget, &settings, "day", 3000, "eco");
            assert!(!engine.active_alerts.contains_key("month80"));
            let alert = &engine.active_alerts["month100"];
            assert_eq!(alert.severity, "critical");
            assert_eq!(alert.last_sent_ts, 2000);
            assert_eq!(alert.reminder_interval_min, 15);
            assert_eq!(alert.send_count, 1);
        }
    }

    #[test]
    fn manual_mode_selection_cancels_active_auto_boost_and_holds_until_game_exits() {
        let mut engine = PowerAutomationEngine::new(Box::new(StubController));
        let mut settings = AppSettings::default();
        settings.power_automation.active_mode = "balanced".into();
        settings.power_automation.auto_game_boost = true;
        let icons = HashMap::new();
        let mut bp = BaselineProfileState::default();

        let make_game_tick = |ts: i64| RawSensorTick {
            ts,
            foreground_app_key: "zenless-zone-zero".into(),
            gpu_util_pct: 55.0,
            gpu_watts: 85.0,
            is_fullscreen_app: true,
            user_active: true,
            apps: vec![AppLiveMetric {
                app_key: "zenless-zone-zero".into(),
                name: "Zenless Zone Zero".into(),
                exe_name: "ZenlessZoneZero.exe".into(),
                watts: 90.0,
                gpu_pct: 55.0,
                is_foreground: true,
                category: Some("game".into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut snap = LiveSnapshot::default();
        snap.wall_watts = 180.0;
        snap.display_watts = 48.0;

        // Sustain game for >= 5s -> Auto-Boost activates and emits Activated transition
        let out0 = engine.process_tick(&make_game_tick(1_000), &snap, &settings, &icons, &mut bp);
        assert!(!out0.automation.game_boost_active);
        let out1 = engine.process_tick(&make_game_tick(6_500), &snap, &settings, &icons, &mut bp);
        assert!(out1.automation.game_boost_active);
        assert_eq!(out1.automation.effective_mode, "freedom");
        assert_eq!(
            out1.boost_transition,
            Some(BoostTransitionEvent::Activated {
                reason: "Game".into(),
                app_name: "Zenless Zone Zero".into(),
            })
        );

        // User manually clicks "Cân bằng" while game is STILL running -> boost cancels immediately!
        let cancelled = engine.apply_manual_mode("balanced", &settings);
        assert!(cancelled);

        // Even 70s later with the SAME game still running, Auto-Boost stays suppressed
        let out2 = engine.process_tick(&make_game_tick(76_500), &snap, &settings, &icons, &mut bp);
        assert!(!out2.automation.game_boost_active);
        assert_eq!(out2.automation.effective_mode, "balanced");
        assert_eq!(out2.automation.active_power_plan, "balanced");

        // User exits the game -> after 10s clean desktop, Auto-Boost re-arms
        let desktop_tick = |ts: i64| RawSensorTick {
            ts,
            foreground_app_key: "chrome".into(),
            gpu_util_pct: 5.0,
            gpu_watts: 12.0,
            user_active: true,
            ..Default::default()
        };
        let _ = engine.process_tick(&desktop_tick(80_000), &snap, &settings, &icons, &mut bp);
        let _ = engine.process_tick(&desktop_tick(91_000), &snap, &settings, &icons, &mut bp);

        // Launching a new game re-activates Auto-Boost after 5s sustain
        let _ = engine.process_tick(&make_game_tick(95_000), &snap, &settings, &icons, &mut bp);
        let out3 = engine.process_tick(&make_game_tick(101_000), &snap, &settings, &icons, &mut bp);
        assert!(out3.automation.game_boost_active);
        assert_eq!(out3.automation.effective_mode, "freedom");
    }

    #[test]
    fn manual_mode_switch_on_desktop_does_not_suppress_next_game_auto_boost() {
        let mut engine = PowerAutomationEngine::new(Box::new(StubController));
        let mut settings = AppSettings::default();
        settings.power_automation.active_mode = "balanced".into();
        settings.power_automation.auto_game_boost = true;
        let icons = HashMap::new();
        let mut bp = BaselineProfileState::default();
        let mut snap = LiveSnapshot::default();
        snap.wall_watts = 160.0;
        snap.display_watts = 48.0;

        // Manual switch when NOT boosted
        let cancelled = engine.apply_manual_mode("balanced", &settings);
        assert!(!cancelled);

        // Launch game 2 seconds later -> MUST still Auto-Boost after 5s sustain!
        let game = |ts: i64| RawSensorTick {
            ts,
            foreground_app_key: "genshin-impact".into(),
            gpu_util_pct: 60.0,
            gpu_watts: 90.0,
            is_fullscreen_app: true,
            user_active: true,
            ..Default::default()
        };
        let _ = engine.process_tick(&game(2_000), &snap, &settings, &icons, &mut bp);
        let out = engine.process_tick(&game(7_500), &snap, &settings, &icons, &mut bp);
        assert!(out.automation.game_boost_active);
        assert_eq!(out.automation.effective_mode, "freedom");
    }

    #[test]
    fn exits_game_mode_within_5s_when_game_process_closes() {
        let mut engine = PowerAutomationEngine::new(Box::new(StubController));
        let mut settings = AppSettings::default();
        settings.power_automation.active_mode = "balanced".into();
        settings.power_automation.auto_game_boost = true;
        let icons = HashMap::new();
        let mut bp = BaselineProfileState::default();
        let mut snap = LiveSnapshot::default();
        snap.wall_watts = 160.0;
        snap.display_watts = 48.0;

        let make_game_tick = |ts: i64| RawSensorTick {
            ts,
            foreground_app_key: "zenless-zone-zero".into(),
            gpu_util_pct: 55.0,
            gpu_watts: 85.0,
            is_fullscreen_app: true,
            user_active: true,
            apps: vec![AppLiveMetric {
                app_key: "zenless-zone-zero".into(),
                name: "Zenless Zone Zero".into(),
                exe_name: "ZenlessZoneZero.exe".into(),
                watts: 90.0,
                gpu_pct: 55.0,
                is_foreground: true,
                category: Some("game".into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        let make_desktop_tick = |ts: i64| RawSensorTick {
            ts,
            foreground_app_key: "chrome".into(),
            gpu_util_pct: 4.0,
            gpu_watts: 12.0,
            is_fullscreen_app: false,
            user_active: true,
            apps: vec![AppLiveMetric {
                app_key: "chrome".into(),
                name: "Google Chrome".into(),
                exe_name: "chrome.exe".into(),
                watts: 8.0,
                gpu_pct: 2.0,
                is_foreground: true,
                category: Some("browser".into()),
                ..Default::default()
            }],
            ..Default::default()
        };

        // Activate Game Mode after 5s sustain
        let _ = engine.process_tick(&make_game_tick(1_000), &snap, &settings, &icons, &mut bp);
        let active = engine.process_tick(&make_game_tick(6_500), &snap, &settings, &icons, &mut bp);
        assert!(active.automation.game_boost_active);

        // User closes the game completely -> at +2s holds briefly (no 1-tick flicker)
        let brief = engine.process_tick(&make_desktop_tick(8_500), &snap, &settings, &icons, &mut bp);
        assert!(brief.automation.game_boost_active);

        // At +4.5s after game exited -> Game Mode MUST turn off immediately (not 90s!)
        let exited = engine.process_tick(&make_desktop_tick(11_000), &snap, &settings, &icons, &mut bp);
        assert!(!exited.automation.game_boost_active);
        assert_eq!(exited.automation.effective_mode, "balanced");
        assert_eq!(
            exited.boost_transition,
            Some(BoostTransitionEvent::Deactivated {
                prev_reason: "Game".into(),
                returned_mode: "balanced".into(),
            })
        );
    }

    #[test]
    fn holds_game_mode_briefly_on_alt_tab_while_game_still_running_then_exits_at_15s() {
        let mut engine = PowerAutomationEngine::new(Box::new(StubController));
        let mut settings = AppSettings::default();
        settings.power_automation.active_mode = "balanced".into();
        settings.power_automation.auto_game_boost = true;
        let icons = HashMap::new();
        let mut bp = BaselineProfileState::default();
        let mut snap = LiveSnapshot::default();
        snap.wall_watts = 160.0;
        snap.display_watts = 48.0;

        let make_game_tick = |ts: i64| RawSensorTick {
            ts,
            foreground_app_key: "zenless-zone-zero".into(),
            gpu_util_pct: 55.0,
            gpu_watts: 85.0,
            is_fullscreen_app: true,
            user_active: true,
            apps: vec![AppLiveMetric {
                app_key: "zenless-zone-zero".into(),
                name: "Zenless Zone Zero".into(),
                exe_name: "ZenlessZoneZero.exe".into(),
                watts: 90.0,
                gpu_pct: 55.0,
                is_foreground: true,
                category: Some("game".into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        // User Alt-Tabs to Chrome while the game process stays open at low idle load in background
        let make_alttab_tick = |ts: i64| RawSensorTick {
            ts,
            foreground_app_key: "chrome".into(),
            gpu_util_pct: 5.0,
            gpu_watts: 15.0,
            is_fullscreen_app: false,
            user_active: true,
            apps: vec![
                AppLiveMetric {
                    app_key: "chrome".into(),
                    name: "Google Chrome".into(),
                    exe_name: "chrome.exe".into(),
                    watts: 8.0,
                    gpu_pct: 2.0,
                    is_foreground: true,
                    category: Some("browser".into()),
                    ..Default::default()
                },
                AppLiveMetric {
                    app_key: "zenless-zone-zero".into(),
                    name: "Zenless Zone Zero".into(),
                    exe_name: "ZenlessZoneZero.exe".into(),
                    watts: 4.0,
                    gpu_pct: 1.0,
                    is_foreground: false,
                    category: Some("game".into()),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        let _ = engine.process_tick(&make_game_tick(1_000), &snap, &settings, &icons, &mut bp);
        let active = engine.process_tick(&make_game_tick(6_500), &snap, &settings, &icons, &mut bp);
        assert!(active.automation.game_boost_active);

        // At +6s while game is still open in background -> holds smoothly so DisplayPort doesn't blink
        let holding = engine.process_tick(&make_alttab_tick(12_500), &snap, &settings, &icons, &mut bp);
        assert!(holding.automation.game_boost_active);

        // At +16s on desktop -> cleanly returns to Balanced mode
        let exited = engine.process_tick(&make_alttab_tick(22_500), &snap, &settings, &icons, &mut bp);
        assert!(!exited.automation.game_boost_active);
        assert_eq!(exited.automation.effective_mode, "balanced");
    }

    #[test]
    fn background_auto_boost_does_not_pollute_unrelated_foreground_app_baseline() {
        let mut engine = PowerAutomationEngine::new(Box::new(StubController));
        let mut settings = AppSettings::default();
        settings.power_automation.active_mode = "balanced".into();
        settings.power_automation.auto_game_boost = true;
        let icons = HashMap::new();
        let mut bp = BaselineProfileState::default();

        // Game runs in background at 90% GPU while user Alt-Tabs to ChatGPT
        let make_tick = |ts: i64| RawSensorTick {
            ts,
            foreground_app_key: "chatgpt".into(),
            cpu_util_pct: 25.0,
            gpu_util_pct: 90.0,
            gpu_watts: 135.0,
            current_refresh_hz: 180,
            supported_refresh_rates: vec![60, 120, 180],
            user_active: true,
            apps: vec![
                AppLiveMetric {
                    app_key: "chatgpt".into(),
                    name: "ChatGPT".into(),
                    exe_name: "ChatGPT.exe".into(),
                    watts: 6.0,
                    gpu_pct: 2.0,
                    is_foreground: true,
                    category: Some("other".into()),
                    ..Default::default()
                },
                AppLiveMetric {
                    app_key: "zenless-zone-zero".into(),
                    name: "Zenless Zone Zero".into(),
                    exe_name: "ZenlessZoneZero.exe".into(),
                    watts: 135.0,
                    gpu_pct: 88.0,
                    is_foreground: false,
                    category: Some("game".into()),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let mut snap = LiveSnapshot::default();
        snap.wall_watts = 272.0;
        snap.display_watts = 48.0;
        snap.foreground_app_key = "chatgpt".into();

        let _ = engine.process_tick(&make_tick(1_000), &snap, &settings, &icons, &mut bp);
        let active = engine.process_tick(&make_tick(6_500), &snap, &settings, &icons, &mut bp);
        assert!(active.automation.game_boost_active);
        let _ = engine.process_tick(&make_tick(8_000), &snap, &settings, &icons, &mut bp);

        assert!(bp.buckets.contains_key("game-heavy"));
        assert!(
            !bp.app_buckets.contains_key("chatgpt|game-heavy"),
            "background game boost must never pollute chatgpt|game-heavy app_buckets"
        );
    }

    use crate::db::EnergyStore;
    use crate::types::{
        AppMediaActivitySample, KeepAwakeAppRule, KeepAwakeSchedule, SleepToShutdownCapability,
        StageProfileConfig,
    };
    use chrono::TimeZone;
    use std::sync::{Arc, Mutex};

    struct RecordingStubController {
        events: Arc<Mutex<Vec<String>>>,
        system_active: std::sync::atomic::AtomicBool,
        update_check: Arc<Mutex<UpdateInstallationCheck>>,
        update_checks: Arc<std::sync::atomic::AtomicUsize>,
        power_epoch: Arc<std::sync::atomic::AtomicU64>,
        timed: Option<Arc<Mutex<FakeSleepTimer>>>,
        wake_on_update_poll: bool,
        update_barriers: Option<(std::sync::mpsc::Sender<()>, Mutex<std::sync::mpsc::Receiver<()>>)>,
        defer_sleep_commit: bool,
        monitor_off_ok: Arc<std::sync::atomic::AtomicBool>,
    }

    struct FakeSleepTimer {
        progress: TimerProgress,
        arm_result: StartResult,
        priority: bool,
        hold: bool,
        fresh: bool,
        cancel_reason: Option<TimerCancel>,
    }

    impl RecordingStubController {
        fn new() -> (Self, Arc<Mutex<Vec<String>>>) {
            let events = Arc::new(Mutex::new(Vec::new()));
            (
                Self {
                    events: events.clone(),
                    system_active: Default::default(),
                    update_check: Arc::new(Mutex::new(UpdateInstallationCheck::Clear)),
                    update_checks: Default::default(),
                    power_epoch: Default::default(),
                    timed: None,
                    wake_on_update_poll: false,
                    update_barriers: None,
                    defer_sleep_commit: false,
                    monitor_off_ok: Arc::new(std::sync::atomic::AtomicBool::new(true)),
                },
                events,
            )
        }
    }

    impl SystemController for RecordingStubController {
        fn set_power_plan(&self, plan: &str) -> bool {
            self.events.lock().unwrap().push(format!("plan:{plan}"));
            true
        }
        fn set_refresh_rate(&self, hz: u32) -> Option<u32> {
            self.events.lock().unwrap().push(format!("hz:{hz}"));
            Some(hz)
        }
        fn set_app_eco(&self, app_key: &str, enable: bool) -> usize {
            self.events
                .lock()
                .unwrap()
                .push(format!("eco:{app_key}:{enable}"));
            1
        }
        fn set_app_freeze(&self, app_key: &str, freeze: bool) -> usize {
            self.events
                .lock()
                .unwrap()
                .push(format!("freeze:{app_key}:{freeze}"));
            1
        }
        fn trigger_monitor_off(&self) -> bool {
            self.events.lock().unwrap().push("monitor_off".into());
            self.monitor_off_ok.load(std::sync::atomic::Ordering::Relaxed)
        }
        fn trigger_sleep(&self) -> bool {
            self.events.lock().unwrap().push("sleep".into());
            true
        }
        fn trigger_shutdown_nonforced(&self) -> bool {
            self.events
                .lock()
                .unwrap()
                .push("shutdown_nonforced".into());
            true
        }
        fn start_sleep_shutdown_timer(&self, _raw: &RawSensorTick, minutes: u32, gate: Arc<IdleCountdownGate>, generation: u64) -> StartResult {
            let Some(timer) = self.timed.as_ref() else { return StartResult::OrdinarySleep };
            let mut timer = timer.lock().unwrap();
            self.events.lock().unwrap().push(format!("arm:{minutes}"));
            if timer.arm_result == StartResult::Queued {
                if !self.defer_sleep_commit && !gate.commit(generation) { return StartResult::Cancelled; }
                timer.progress = TimerProgress::Armed;
                if !self.defer_sleep_commit { self.events.lock().unwrap().push("timed_sleep".into()); }
            }
            timer.arm_result
        }

        fn sleep_shutdown_progress(&self) -> TimerProgress {
            self.timed.as_ref().map_or(TimerProgress::Inactive, |timer| timer.lock().unwrap().progress)
        }

        fn cancel_sleep_shutdown_timer(&self, reason: TimerCancel) -> bool {
            self.timed.as_ref().is_some_and(|timer| {
                let mut timer = timer.lock().unwrap();
                if timer.progress == TimerProgress::Inactive {
                    return false;
                }
                timer.progress = TimerProgress::Inactive;
                timer.cancel_reason = Some(reason);
                true
            })
        }

        fn dispatch_sleep_shutdown(&self, id: u64, _raw: &RawSensorTick, commit_allowed: &dyn Fn() -> bool) -> DispatchResult {
            if !commit_allowed() {
                return DispatchResult::Revoked;
            }
            let mut timer = self.timed.as_ref().unwrap().lock().unwrap();
            if !matches!(timer.progress, TimerProgress::Ready { id: current, .. } if current == id)
                || timer.priority || timer.hold || !timer.fresh
            {
                return DispatchResult::Revoked;
            }
            timer.progress = TimerProgress::Inactive;
            self.events.lock().unwrap().push("timed_shutdown_nonforced".into());
            DispatchResult::Requested
        }

        fn scheduled_wake_takes_priority(&self) -> bool {
            self.timed.as_ref().is_some_and(|timer| timer.lock().unwrap().priority)
        }

        fn can_dispatch_idle_power(&self, _raw: &RawSensorTick) -> bool {
            self.timed.as_ref().is_none_or(|timer| timer.lock().unwrap().fresh)
        }

        fn has_system_power_hold(&self) -> bool {
            self.system_keep_awake_active() || self.timed.as_ref().is_some_and(|timer| timer.lock().unwrap().hold)
        }

        fn poll_update_installation(&self) -> UpdateInstallationCheck {
            use std::sync::atomic::Ordering::Relaxed;
            self.update_checks.fetch_add(1, Relaxed);
            if let Some((entered, proceed)) = &self.update_barriers {
                entered.send(()).unwrap();
                proceed.lock().unwrap().recv_timeout(std::time::Duration::from_secs(5)).unwrap();
            }
            if self.wake_on_update_poll {
                self.timed.as_ref().unwrap().lock().unwrap().priority = true;
            }
            *self.update_check.lock().unwrap()
        }
        fn set_display_keep_awake(&self, required: bool) {
            self.events
                .lock()
                .unwrap()
                .push(format!("keep_awake:{required}"));
        }
        fn update_system_keep_awake(&self, deadline: Option<std::time::Instant>) -> bool {
            use std::sync::atomic::Ordering::Relaxed;
            let active = deadline.is_some();
            if self.system_active.swap(active, Relaxed) != active {
                self.events.lock().unwrap().push(format!("system_request:{active}"));
            }
            active
        }
        fn system_keep_awake_active(&self) -> bool {
            self.system_active.load(std::sync::atomic::Ordering::Relaxed)
        }
        fn compute_power_epoch(&self) -> Option<u64> {
            Some(self.power_epoch.load(std::sync::atomic::Ordering::Relaxed))
        }
        fn send_power_countdown_toast(&self, action: &str, remaining_sec: u64, _headline: &str, _generation: Option<u64>) {
            self.events
                .lock()
                .unwrap()
                .push(format!("countdown_toast:{action}:{remaining_sec}"));
        }
        fn send_toast(&self, _: &ActiveAlertItem, _: &str) {}
    }

    fn base_snap() -> LiveSnapshot {
        let mut s = LiveSnapshot::default();
        s.wall_watts = 110.0;
        s.display_watts = 42.0;
        s.psu_efficiency = 0.9;
        s
    }

    #[test]
    fn system_request_is_opt_in_independent_of_display_and_released_on_wake_and_exit() {
        let (ctl, events) = RecordingStubController::new();
        let power_epoch = ctl.power_epoch.clone();
        let mut engine = PowerAutomationEngine::new(Box::new(ctl));
        let mut settings: AppSettings = serde_json::from_str("{}").unwrap();
        let mut baseline = BaselineProfileState::default();
        let mut tick = |engine: &mut PowerAutomationEngine, settings: &AppSettings, offset: i64| {
            engine.process_tick(
                &RawSensorTick {
                    ts: 1_700_000_000_000 + offset,
                    gpu_video_encode_pct: 95.0,
                    compute_processes: vec![crate::types::ComputeProcessSample {
                        pid: 55,
                        exe_name: "ollama.exe".into(),
                        creation_filetime: Some("01dc7c304d7cc001".into()),
                        cpu_pct: 12.0,
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                &base_snap(), settings, &HashMap::new(), &mut baseline,
            ).automation.idle_status.unwrap().system_keep_awake_active
        };
        assert!(!tick(&mut engine, &settings, 0));
        assert!(!tick(&mut engine, &settings, 1500));
        settings.power_automation.idle_policy.keep_system_awake_for_compute = true;
        assert!(!tick(&mut engine, &settings, 3000));
        assert!(tick(&mut engine, &settings, 4500));
        assert!(engine.trigger_manual_monitor_off(1_700_000_004_600, false));
        assert!(engine.ctl.system_keep_awake_active());
        assert_eq!(events.lock().unwrap().as_slice(), ["system_request:true", "monitor_off"]);

        power_epoch.store(1, std::sync::atomic::Ordering::Relaxed);
        assert!(!tick(&mut engine, &settings, 6000));
        assert!(!tick(&mut engine, &settings, 7500));
        assert!(tick(&mut engine, &settings, 9000));
        settings.power_automation.idle_policy.dry_run = true;
        assert!(!tick(&mut engine, &settings, 10500));
        settings.power_automation.idle_policy.dry_run = false;
        assert!(!tick(&mut engine, &settings, 12000));
        assert!(tick(&mut engine, &settings, 13500));
        engine.release_keep_awake_on_exit();
        assert!(!engine.ctl.system_keep_awake_active());
    }

    #[test]
    fn active_compute_hold_blocks_automatic_system_power_but_allows_monitor_off() {
        for action in ["sleep", "shutdown_nonforced"] {
            let (ctl, events) = RecordingStubController::new();
            let mut engine = PowerAutomationEngine::new(Box::new(ctl));
            let mut settings = AppSettings::default();
            let policy = &mut settings.power_automation.idle_policy;
            policy.use_custom_policy = true;
            policy.keep_system_awake_for_compute = true;
            policy.profiles.default = StageProfileConfig {
                monitor_off_enabled: true,
                monitor_off_min: 1,
                sleep_enabled: action == "sleep",
                sleep_after_min: 1,
                shutdown_enabled: action == "shutdown_nonforced",
                shutdown_after_min: 1,
            };
            let mut baseline = BaselineProfileState::default();
            for elapsed in (0..=240).step_by(2) {
                let raw = RawSensorTick {
                    ts: 1_700_000_000_000 + elapsed * 1000,
                    idle_sec: 60.0 + elapsed as f64,
                    display_off_confirmed: elapsed >= 2,
                    compute_processes: vec![crate::types::ComputeProcessSample {
                        pid: 37, exe_name: "ffmpeg.exe".into(), gpu_encode_pct: 30.0,
                        creation_filetime: Some("01dc7c304d7cc001".into()),
                        ..Default::default()
                    }],
                    ..Default::default()
                };
                let status = engine.process_tick(&raw, &base_snap(), &settings, &HashMap::new(), &mut baseline)
                    .automation.idle_status.unwrap();
                let events = events.lock().unwrap();
                assert!(!events.iter().any(|event| event == action));
                if elapsed >= 4 {
                    assert!(status.system_keep_awake_active);
                }
            }
            let events = events.lock().unwrap();
            assert!(events.iter().any(|event| event == "monitor_off"));
            assert!(events.iter().any(|event| event == "system_request:true"));
        }
    }

    #[test]
    fn direct_countdown_veto_is_generation_scoped_and_commit_wins_only_once() {
        let gate = IdleCountdownGate::new();
        gate.open(41);
        assert!(!gate.cancel(40));
        assert!(gate.commit(41));
        assert!(!gate.cancel(41));
        assert!(!gate.commit(41));
        gate.retire();
        gate.open(42);
        assert!(!gate.cancel(41));
        assert!(gate.cancel(42));
        assert!(!gate.commit(42));
        assert!(!gate.cancel(42));
    }

    #[test]
    fn explicit_reset_retires_old_countdown_and_preserves_new_generation() {
        let (ctl, _) = RecordingStubController::new();
        let mut engine = PowerAutomationEngine::new(Box::new(ctl));
        let gate = engine.idle_countdown_handle();
        engine.reconcile_idle_countdown(Some("shutdown"), false, true);
        let old = engine.generation_for_action("shutdown").unwrap();
        #[cfg(windows)]
        {
            assert!(engine.begin_wake_edit(1_700_000_000_000));
            assert!(!gate.cancel(old));
            engine.finish_wake_edit();
        }
        engine.invalidate_sleep_timer_settings();
        assert!(!gate.cancel(old));
        engine.reconcile_idle_countdown(Some("shutdown"), false, true);
        let new = engine.generation_for_action("shutdown").unwrap();
        assert_ne!(new, old);
        assert!(!gate.cancel(old));
        assert!(gate.is_open(new));
        engine.release_keep_awake_on_exit();
        assert!(!gate.cancel(new));
    }

    #[test]
    fn queued_sleep_handoff_keeps_old_veto_until_actual_commit_or_revocation() {
        let (ctl, _) = RecordingStubController::new();
        let mut engine = PowerAutomationEngine::new(Box::new(ctl));
        let gate = engine.idle_countdown_handle();
        for cancelled in [true, false] {
            engine.reconcile_idle_countdown(Some("sleep"), false, true);
            let generation = engine.generation_for_action("sleep").unwrap();
            engine.idle_sleep_handoff = true;
            engine.reconcile_idle_countdown(None, false, false);
            assert!(gate.is_open(generation));
            if cancelled {
                assert!(gate.cancel(generation));
                assert!(!gate.commit(generation));
                assert!(engine.idle_sleep_handoff_live(), "late winning veto remains until consumed");
            } else {
                gate.revoke(generation);
                assert!(!gate.cancel(generation));
                assert!(!gate.commit(generation));
            }
            engine.retire_idle_countdown();
        }
    }

    #[test]
    fn settings_or_failed_manual_monitor_off_restarts_full_warning_and_toast() {
        for failed_manual in [false, true] {
        let (ctl, events) = RecordingStubController::new();
        let monitor_off_ok = ctl.monitor_off_ok.clone();
        let mut engine = PowerAutomationEngine::new(Box::new(ctl));
        let gate = engine.idle_countdown_handle();
        let mut settings = AppSettings::default();
        let policy = &mut settings.power_automation.idle_policy;
        policy.use_custom_policy = true;
        policy.profiles.default = StageProfileConfig {
            monitor_off_enabled: true, monitor_off_min: 1,
            sleep_enabled: false, sleep_after_min: 1,
            shutdown_enabled: true, shutdown_after_min: 2,
        };
        let mut baseline = BaselineProfileState::default();
        let mut tick = |engine: &mut PowerAutomationEngine, elapsed: i64| {
            engine.process_tick(&RawSensorTick {
                ts: 1_700_000_000_000 + elapsed * 1_000, idle_sec: 60.0 + elapsed as f64,
                display_off_confirmed: elapsed >= 2, ..Default::default()
            }, &base_snap(), &settings, &HashMap::new(), &mut baseline).automation.idle_status.unwrap()
        };
        let mut first = None;
        for elapsed in (0..=120).step_by(2) {
            if let Some(pending) = tick(&mut engine, elapsed).pending_countdown { first = pending.generation; }
        }
        let first = first.expect("original generation").parse::<u64>().unwrap();
        if failed_manual {
            monitor_off_ok.store(false, std::sync::atomic::Ordering::Relaxed);
            assert!(!engine.trigger_manual_monitor_off(1_700_000_120_001, false));
            monitor_off_ok.store(true, std::sync::atomic::Ordering::Relaxed);
        } else {
            engine.invalidate_sleep_timer_settings();
        }
        assert!(!gate.cancel(first));
        let mut replacement = None;
        for elapsed in (122..=310).step_by(2) {
            let status = tick(&mut engine, elapsed);
            if let Some(pending) = status.pending_countdown {
                let new = pending.generation.unwrap().parse::<u64>().unwrap();
                assert_ne!(new, first);
                assert_eq!(pending.remaining_sec, pending.total_sec, "fresh token must receive complete warning");
                replacement = Some(new);
                break;
            }
        }
        let replacement = replacement.expect("new warning after reanchor");
        assert!(!gate.cancel(first));
        assert!(gate.cancel(replacement));
        assert_eq!(events.lock().unwrap().iter().filter(|e| e.starts_with("countdown_toast:shutdown:")).count(), 2);
        assert!(!events.lock().unwrap().iter().any(|e| e == "shutdown_nonforced"));
        }
    }

    #[test]
    fn blocker_reset_race_latches_old_veto_only_for_same_idle_episode() {
        let (ctl, events) = RecordingStubController::new();
        let mut engine = PowerAutomationEngine::new(Box::new(ctl));
        let gate = engine.idle_countdown_handle();
        let mut settings = AppSettings::default();
        let policy = &mut settings.power_automation.idle_policy;
        policy.use_custom_policy = true;
        policy.profiles.default = StageProfileConfig {
            monitor_off_enabled: true, monitor_off_min: 1,
            sleep_enabled: false, sleep_after_min: 1,
            shutdown_enabled: true, shutdown_after_min: 2,
        };
        policy.keep_awake_apps.push(KeepAwakeAppRule { app_key: "opera".into(), ..Default::default() });
        let mut baseline = BaselineProfileState::default();
        let mut token = None;
        for elapsed in (0..=120).step_by(2) {
            let status = engine.process_tick(&RawSensorTick {
                ts: 1_700_000_000_000 + elapsed * 1_000, idle_sec: 60.0 + elapsed as f64,
                display_off_confirmed: elapsed >= 2, ..Default::default()
            }, &base_snap(), &settings, &HashMap::new(), &mut baseline).automation.idle_status.unwrap();
            if let Some(pending) = status.pending_countdown { token = pending.generation; }
        }
        let old = token.unwrap().parse::<u64>().unwrap();
        let episode = engine.idle_engine.idle_episode_id();
        // Deterministic interleaving: pure tick exits countdown because media
        // blocker appears; callback wins CAS before engine reconciles tokens.
        let blocked = RawSensorTick {
            ts: 1_700_000_122_000, idle_sec: 182.0, display_off_confirmed: false,
            media_activity: vec![AppMediaActivitySample { app_key: "opera".into(), audio_active: true,
                audio_peak: 0.05, ..Default::default() }], ..Default::default()
        };
        let out = engine.idle_engine.tick(&blocked, &settings.power_automation, blocked.ts);
        assert!(out.status.pending_countdown.is_none());
        assert_eq!(engine.idle_engine.idle_episode_id(), episode);
        assert!(gate.cancel(old));
        assert!(engine.reconcile_idle_countdown(None, false, false));
        for elapsed in (124..=400).step_by(2) {
            let status = engine.process_tick(&RawSensorTick {
                ts: 1_700_000_000_000 + elapsed * 1_000, idle_sec: 60.0 + elapsed as f64,
                display_off_confirmed: true, ..Default::default()
            }, &base_snap(), &settings, &HashMap::new(), &mut baseline).automation.idle_status.unwrap();
            assert!(status.pending_countdown.is_none());
        }
        assert!(!events.lock().unwrap().iter().any(|e| e == "shutdown_nonforced"));
        // A genuine input begins a different episode. A stale token cannot
        // alter it, nor can old-action fallback latch it directly.
        let raw = RawSensorTick { ts: 1_700_000_402_000, idle_sec: 0.0, ..Default::default() };
        engine.process_tick(&raw, &base_snap(), &settings, &HashMap::new(), &mut baseline);
        assert_ne!(engine.idle_engine.idle_episode_id(), episode);
        assert!(!gate.cancel(old));
        assert!(!engine.idle_engine.cancel_action_for_episode(episode, "shutdown"));
    }

    #[test]
    fn queued_presleep_veto_survives_native_cleanup_and_does_not_rearm_same_idle_episode() {
        let (mut ctl, events) = RecordingStubController::new();
        let timer = Arc::new(Mutex::new(FakeSleepTimer {
            progress: TimerProgress::Inactive, arm_result: StartResult::Queued,
            priority: false, hold: false, fresh: true, cancel_reason: None,
        }));
        ctl.timed = Some(timer.clone());
        ctl.defer_sleep_commit = true;
        let mut engine = PowerAutomationEngine::new(Box::new(ctl));
        let gate = engine.idle_countdown_handle();
        let mut settings = AppSettings::default();
        let policy = &mut settings.power_automation.idle_policy;
        policy.use_custom_policy = true;
        policy.profiles.default = StageProfileConfig {
            monitor_off_enabled: false, monitor_off_min: 1,
            sleep_enabled: true, sleep_after_min: 1,
            shutdown_enabled: true, shutdown_after_min: 10,
        };
        let mut baseline = BaselineProfileState::default();
        let mut tick = |engine: &mut PowerAutomationEngine, elapsed: i64, idle: f64| {
            engine.process_tick(&RawSensorTick {
                ts: 1_700_000_000_000 + elapsed * 1_000, idle_sec: idle,
                sleep_to_shutdown_capability: Some(SleepToShutdownCapability { supported: true, ..Default::default() }),
                shutdown_workload: Some(crate::types::ShutdownWorkloadInputs { processes: true, cpu_activity: true, gpu_engines: true }),
                ..Default::default()
            }, &base_snap(), &settings, &HashMap::new(), &mut baseline).automation.idle_status.unwrap()
        };
        let mut generation = None;
        for elapsed in (0..=62).step_by(2) {
            if let Some(pending) = tick(&mut engine, elapsed, 90.0 + elapsed as f64).pending_countdown { generation = pending.generation; }
        }
        let generation = generation.unwrap().parse::<u64>().unwrap();
        assert_eq!(timer.lock().unwrap().progress, TimerProgress::Armed);
        assert!(gate.cancel(generation));
        // Model Cancel while telemetry owned AppCore: the next tick consumes
        // the atomic veto and clears the native timer ownership side state.
        for elapsed in (64..=300).step_by(2) {
            let status = tick(&mut engine, elapsed, 90.0 + elapsed as f64);
            assert!(status.pending_countdown.is_none());
        }
        assert_eq!(timer.lock().unwrap().progress, TimerProgress::Inactive);
        assert_eq!(timer.lock().unwrap().cancel_reason, Some(TimerCancel::Manual));
        let events = events.lock().unwrap();
        assert_eq!(events.iter().filter(|e| *e == "arm:10").count(), 1);
        assert!(!events.iter().any(|e| e == "timed_sleep" || e == "sleep" || e == "shutdown_nonforced"));
    }

    #[test]
    fn direct_shutdown_veto_wins_while_core_is_in_update_preflight() {
        let (mut ctl, events) = RecordingStubController::new();
        let (entered, entered_rx) = std::sync::mpsc::channel();
        let (proceed_tx, proceed) = std::sync::mpsc::channel();
        ctl.update_barriers = Some((entered, Mutex::new(proceed)));
        let mut engine = PowerAutomationEngine::new(Box::new(ctl));
        let gate = engine.idle_countdown_handle();
        let mut settings = AppSettings::default();
        let policy = &mut settings.power_automation.idle_policy;
        policy.use_custom_policy = true;
        policy.profiles.default = StageProfileConfig {
            monitor_off_enabled: true, monitor_off_min: 1,
            sleep_enabled: false, sleep_after_min: 1,
            shutdown_enabled: true, shutdown_after_min: 2,
        };
        let mut baseline = BaselineProfileState::default();
        let mut generation = None;
        for elapsed in (0..124).step_by(2) {
            let status = engine.process_tick(&RawSensorTick {
                ts: 1_700_000_000_000 + elapsed * 1_000,
                idle_sec: 60.0 + elapsed as f64,
                display_off_confirmed: elapsed >= 2,
                ..Default::default()
            }, &base_snap(), &settings, &HashMap::new(), &mut baseline).automation.idle_status.unwrap();
            if let Some(pending) = status.pending_countdown {
                generation = pending.generation.map(|token| token.parse::<u64>().unwrap());
            }
        }
        let generation = generation.expect("published countdown generation");
        let worker = std::thread::spawn(move || {
            engine.process_tick(&RawSensorTick {
                ts: 1_700_000_124_000, idle_sec: 184.0, display_off_confirmed: true,
                ..Default::default()
            }, &base_snap(), &settings, &HashMap::new(), &mut baseline).automation.idle_status.unwrap()
        });
        entered_rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert!(!gate.cancel(generation - 1));
        assert!(gate.cancel(generation));
        proceed_tx.send(()).unwrap();
        let status = worker.join().unwrap();
        assert!(status.pending_countdown.is_none());
        assert!(!events.lock().unwrap().iter().any(|event| event == "shutdown_nonforced"));
    }

    #[test]
    fn update_preflight_runs_at_the_final_boundary_and_preserves_monitor_off() {
        use std::sync::atomic::Ordering::Relaxed;
        use UpdateInstallationCheck::*;

        for (sleep, outcome, cancel) in [
            (true, Busy, false),
            (false, Busy, false),
            (false, Unavailable, false),
            (false, Clear, true),
            (false, Clear, false),
        ] {
            let (ctl, events) = RecordingStubController::new();
            let check_count = ctl.update_checks.clone();
            let check_status = ctl.update_check.clone();
            let mut engine = PowerAutomationEngine::new(Box::new(ctl));
            let mut settings = AppSettings::default();
            let policy = &mut settings.power_automation.idle_policy;
            policy.use_custom_policy = true;
            policy.profiles.default = StageProfileConfig {
                monitor_off_enabled: true,
                monitor_off_min: 1,
                sleep_enabled: sleep,
                sleep_after_min: 1,
                shutdown_enabled: !sleep,
                shutdown_after_min: 2,
            };
            let action = if sleep { "sleep" } else { "shutdown_nonforced" };
            let due = if sleep { 64 } else { 124 };
            let mut baseline = BaselineProfileState::default();
            let mut tick = |engine: &mut PowerAutomationEngine, elapsed: i64| {
                engine.process_tick(
                    &RawSensorTick {
                        ts: 1_700_000_000_000 + elapsed * 1_000,
                        idle_sec: 60.0 + elapsed as f64,
                        display_off_confirmed: elapsed >= 2,
                        ..Default::default()
                    },
                    &base_snap(),
                    &settings,
                    &HashMap::new(),
                    &mut baseline,
                ).automation.idle_status.unwrap()
            };

            for elapsed in (0..due).step_by(2) {
                tick(&mut engine, elapsed);
            }
            assert_eq!(check_count.load(Relaxed), 0);
            assert!(events.lock().unwrap().iter().any(|event| event == "monitor_off"));
            assert!(!events.lock().unwrap().iter().any(|event| event == action));

            *check_status.lock().unwrap() = Checking;
            let waiting = tick(&mut engine, due);
            assert_eq!(check_count.load(Relaxed), 1);
            assert!(waiting.pending_countdown.unwrap().can_cancel);
            assert!(!events.lock().unwrap().iter().any(|event| event == action));

            if cancel {
                assert!(engine.cancel_power_countdown());
            }
            *check_status.lock().unwrap() = outcome;
            let resolved = tick(&mut engine, due + 2);
            assert_eq!(check_count.load(Relaxed), if cancel { 1 } else { 2 });
            assert_eq!(
                events.lock().unwrap().iter().filter(|event| *event == action).count(),
                usize::from(outcome == Clear && !cancel),
            );
            let blocker_kind = match outcome {
                Busy => Some("windows_update"),
                Unavailable => Some("windows_update_unavailable"),
                _ => None,
            };
            if let Some(kind) = blocker_kind {
                assert!(resolved.system_blockers.iter().any(|blocker| blocker.kind == kind));
                assert!(resolved.pending_countdown.is_none());
            }
        }
    }

    #[test]
    fn timed_sleep_uses_the_app_entry_point_and_rechecks_vetoes_before_one_nonforced_request() {
        use UpdateInstallationCheck::*;
        const T0: i64 = 1_700_000_000_000;

        for scenario in [
            "confirmed", "dry run", "unsupported", "arm rejected", "no resume", "early resume",
            "manual cancel", "settings", "exit", "work lease", "protection", "stale input",
            "wake priority", "wake before sleep", "update before sleep", "update busy", "update unknown", "cancel during update",
            "process enumeration failed", "cpu counter failed", "gpu counter failed",
        ] {
            let (mut ctl, events) = RecordingStubController::new();
            let timer = Arc::new(Mutex::new(FakeSleepTimer {
                progress: TimerProgress::Inactive,
                arm_result: if scenario == "arm rejected" { StartResult::OrdinarySleep } else { StartResult::Queued },
                priority: scenario == "wake before sleep", hold: false, fresh: true, cancel_reason: None,
            }));
            ctl.timed = Some(timer.clone());
            let update = ctl.update_check.clone();
            if scenario == "update before sleep" {
                *update.lock().unwrap() = Busy;
            }
            let mut engine = PowerAutomationEngine::new(Box::new(ctl));
            let mut settings = AppSettings::default();
            let policy = &mut settings.power_automation.idle_policy;
            policy.use_custom_policy = true;
            policy.dry_run = scenario == "dry run";
            policy.profiles.default = StageProfileConfig {
                monitor_off_enabled: false, monitor_off_min: 1,
                sleep_enabled: true, sleep_after_min: 1,
                shutdown_enabled: true, shutdown_after_min: 10,
            };
            let mut baseline = BaselineProfileState::default();
            let mut tick = |engine: &mut PowerAutomationEngine, settings: &AppSettings, elapsed: i64, protected: bool| {
                engine.process_tick(
                    &RawSensorTick {
                        ts: T0 + elapsed * 1_000,
                        idle_sec: 90.0 + elapsed as f64,
                        gpu_video_encode_pct: if protected { 90.0 } else { 0.0 },
                        shutdown_workload: Some(crate::types::ShutdownWorkloadInputs {
                            processes: elapsed != 784 || scenario != "process enumeration failed",
                            cpu_activity: elapsed != 784 || scenario != "cpu counter failed",
                            gpu_engines: elapsed != 784 || scenario != "gpu counter failed",
                        }),
                        sleep_to_shutdown_capability: Some(SleepToShutdownCapability {
                            supported: scenario != "unsupported", ..Default::default()
                        }),
                        ..Default::default()
                    },
                    &base_snap(), settings, &HashMap::new(), &mut baseline,
                )
            };
            for elapsed in (0..=62).step_by(2) {
                tick(&mut engine, &settings, elapsed, false);
            }
            let started = !matches!(scenario, "dry run" | "unsupported" | "arm rejected" | "update before sleep" | "wake before sleep");
            assert_eq!(timer.lock().unwrap().progress == TimerProgress::Armed, started, "{scenario}");
            if started && !matches!(scenario, "no resume" | "early resume") {
                timer.lock().unwrap().progress = TimerProgress::Grace { id: 7, remaining_sec: 120 };
                tick(&mut engine, &settings, 664, false);
                match scenario {
                    "manual cancel" => assert!(engine.cancel_sleep_timer()),
                    "settings" => {
                        engine.invalidate_sleep_timer_settings();
                        settings.power_automation.idle_policy.profiles.default.shutdown_after_min = 11;
                    }
                    "exit" => engine.release_keep_awake_on_exit(),
                    "work lease" => timer.lock().unwrap().hold = true,
                    "wake priority" => timer.lock().unwrap().priority = true,
                    "stale input" => timer.lock().unwrap().fresh = false,
                    _ => {}
                }
                if timer.lock().unwrap().progress != TimerProgress::Inactive {
                    timer.lock().unwrap().progress = TimerProgress::Ready { id: 7, resumed_utc_ms: T0 + 664_000 };
                }
                *update.lock().unwrap() = match scenario {
                    "update busy" => Busy,
                    "update unknown" => Unavailable,
                    "cancel during update" => Checking,
                    _ => Clear,
                };
                tick(&mut engine, &settings, 784, scenario == "protection");
                if matches!(scenario, "process enumeration failed" | "cpu counter failed" | "gpu counter failed") {
                    assert_eq!(timer.lock().unwrap().cancel_reason, Some(TimerCancel::Protection));
                }
                if scenario == "cancel during update" {
                    assert!(engine.cancel_sleep_timer());
                    *update.lock().unwrap() = Clear;
                }
            } else if scenario == "early resume" {
                assert!(engine.ctl.cancel_sleep_shutdown_timer(TimerCancel::EarlyWake));
            }
            tick(&mut engine, &settings, 786, false);
            tick(&mut engine, &settings, 788, false);
            let events = events.lock().unwrap();
            assert_eq!(events.iter().filter(|e| *e == "timed_shutdown_nonforced").count(),
                usize::from(scenario == "confirmed"), "{scenario}: {events:?}");
            assert!(!events.iter().any(|e| e == "shutdown_nonforced"), "{scenario}: {events:?}");
            if started {
                let arm = events.iter().position(|e| e == "arm:10").unwrap();
                let sleep = events.iter().position(|e| e == "timed_sleep").unwrap();
                assert!(arm < sleep, "{scenario}: {events:?}");
            }
            if matches!(scenario, "arm rejected" | "unsupported" | "wake before sleep") {
                assert!(events.iter().any(|event| event == "sleep"), "{scenario}: {events:?}");
            }
        }
    }

    #[test]
    fn pending_wake_drops_existing_shutdown_warning_and_never_resumes_it() {
        for during_final_preflight in [false, true] {
            let (mut ctl, events) = RecordingStubController::new();
            let timer = Arc::new(Mutex::new(FakeSleepTimer {
                progress: TimerProgress::Inactive,
                arm_result: StartResult::Queued,
                priority: false,
                hold: false,
                fresh: true,
                cancel_reason: None,
            }));
            ctl.timed = Some(timer.clone());
            ctl.wake_on_update_poll = during_final_preflight;
            let update = ctl.update_check.clone();
            let mut engine = PowerAutomationEngine::new(Box::new(ctl));
            let mut settings = AppSettings::default();
            let policy = &mut settings.power_automation.idle_policy;
            policy.use_custom_policy = true;
            policy.profiles.default = StageProfileConfig {
                monitor_off_enabled: false, monitor_off_min: 1,
                sleep_enabled: false, sleep_after_min: 1,
                shutdown_enabled: true, shutdown_after_min: 1,
            };
            let mut baseline = BaselineProfileState::default();
            let mut tick = |elapsed: i64| {
                engine.process_tick(
                    &RawSensorTick {
                        ts: 1_700_000_000_000 + elapsed * 1_000,
                        idle_sec: 90.0 + elapsed as f64,
                        ..Default::default()
                    },
                    &base_snap(), &settings, &HashMap::new(), &mut baseline,
                ).automation.idle_status.unwrap()
            };
            tick(0);
            assert!(tick(2).pending_countdown.is_some());
            for elapsed in (4..=100).step_by(2) {
                tick(elapsed);
            }
            if !during_final_preflight {
                timer.lock().unwrap().priority = true;
            }
            *update.lock().unwrap() = if during_final_preflight {
                UpdateInstallationCheck::Clear
            } else {
                UpdateInstallationCheck::Busy
            };
            for elapsed in (102..=240).step_by(2) {
                let idle = tick(elapsed);
                if elapsed >= 124 || !during_final_preflight {
                    assert!(idle.pending_countdown.is_none(), "at {elapsed}");
                    assert!(idle.system_blockers.iter().any(|blocker| blocker.kind == "scheduled_wake"));
                }
            }
            assert!(timer.lock().unwrap().priority);
            timer.lock().unwrap().priority = false;
            *update.lock().unwrap() = UpdateInstallationCheck::Unavailable;
            assert!(tick(242).pending_countdown.is_none());
            assert_eq!(tick(244).pending_countdown.unwrap().remaining_sec, 120);
            assert!(!events.lock().unwrap().contains(&"shutdown_nonforced".into()));
        }
    }

    #[test]
    fn sleep_capability_and_telemetry_gaps_cannot_authorize_shutdown() {
        for (clock_gap, resume_idle) in [(90_000, 220.0), (-60_000, 220.0), (5_000, 0.0)] {
            let (ctl, events) = RecordingStubController::new();
            let mut engine = PowerAutomationEngine::new(Box::new(ctl));
            let mut settings = AppSettings::default();
            let policy = &mut settings.power_automation.idle_policy;
            policy.use_custom_policy = true;
            policy.profiles.default = StageProfileConfig {
                monitor_off_enabled: false,
                monitor_off_min: 1,
                sleep_enabled: true,
                sleep_after_min: 1,
                shutdown_enabled: true,
                shutdown_after_min: 1,
            };
            let mut baseline = BaselineProfileState::default();
            let mut tick = |offset: i64, idle_sec| {
                engine.process_tick(
                    &RawSensorTick {
                        ts: 1_700_000_000_000 + offset,
                        idle_sec,
                        sleep_to_shutdown_capability: Some(SleepToShutdownCapability {
                            supported: true,
                            code: "supported_s3_rtc".into(),
                            reason_vi: "Hỗ trợ S3".into(),
                        }),
                        ..Default::default()
                    },
                    &base_snap(),
                    &settings,
                    &HashMap::new(),
                    &mut baseline,
                ).automation.idle_status.unwrap()
            };
            for offset in (0..=62_000).step_by(2_000) {
                tick(offset, 60.0 + offset as f64 / 1_000.0);
            }
            assert!(events.lock().unwrap().iter().any(|event| event == "sleep"));
            let status = tick(62_000 + clock_gap, resume_idle);
            assert_ne!(status.next_action.as_deref(), Some("shutdown"));
            assert!(!events.lock().unwrap().iter().any(|event| {
                event == "shutdown_nonforced" || event.starts_with("countdown_toast:shutdown:")
            }));
        }
    }

    #[cfg(windows)]
    #[test]
    fn orca_opt_in_delegates_idle_sleep_to_windows_and_keeps_monitor_off() {
        let (ctl, events) = RecordingStubController::new();
        let mut engine = PowerAutomationEngine::new(Box::new(ctl));
        let mut settings = AppSettings::default();
        let policy = &mut settings.power_automation.idle_policy;
        policy.keep_system_awake_for_orca = true;
        policy.use_custom_policy = true;
        policy.profiles.default = StageProfileConfig {
            monitor_off_enabled: true,
            monitor_off_min: 1,
            sleep_enabled: true,
            sleep_after_min: 1,
            shutdown_enabled: true,
            shutdown_after_min: 1,
        };
        let mut baseline = BaselineProfileState::default();
        for elapsed in (0..=240).step_by(2) {
            let raw = RawSensorTick {
                ts: 1_700_000_000_000 + elapsed * 1000,
                idle_sec: 60.0 + elapsed as f64,
                display_off_confirmed: elapsed >= 4,
                ..Default::default()
            };
            let idle = engine.process_tick(&raw, &base_snap(), &settings, &HashMap::new(), &mut baseline)
                .automation.idle_status.unwrap();
            assert!(!matches!(idle.next_action.as_deref(), Some("sleep" | "shutdown")));
            assert!(idle.pending_countdown.is_none());
        }
        let actions = events.lock().unwrap();
        assert!(actions.iter().any(|event| event == "monitor_off"));
        assert!(!actions.iter().any(|event| event == "sleep" || event == "shutdown_nonforced"));
        let saved = &settings.power_automation.idle_policy.profiles.default;
        assert!(saved.sleep_enabled && saved.shutdown_enabled);
    }

    fn step_ticks<F>(
        engine: &mut PowerAutomationEngine,
        settings: &AppSettings,
        snap: &LiveSnapshot,
        start_ms: i64,
        end_ms: i64,
        mut build_raw: F,
    ) -> TickAutomationOutput
    where
        F: FnMut(i64, f64) -> RawSensorTick,
    {
        let icons = HashMap::new();
        let mut bp = BaselineProfileState::default();
        let mut t = start_ms;
        let step_ms = 10_000_i64;
        loop {
            t = (t + step_ms).min(end_ms);
            let elapsed_sec = (t - start_ms) as f64 / 1000.0;
            let mut raw = build_raw(t, elapsed_sec);
            raw.ts = t;
            let out = engine.process_tick(&raw, snap, settings, &icons, &mut bp);
            if t >= end_ms {
                return out;
            }
        }
    }

    #[test]
    fn shutdown_requires_current_display_confirmation_and_a_full_warning_after_a_late_tick() {
        let (ctl, events) = RecordingStubController::new();
        let mut engine = PowerAutomationEngine::new(Box::new(ctl));
        let mut settings = AppSettings::default();
        let policy = &mut settings.power_automation.idle_policy;
        policy.use_custom_policy = true;
        policy.profiles.default.monitor_off_min = 1;
        policy.profiles.default.shutdown_enabled = true;
        policy.profiles.default.shutdown_after_min = 2;

        let t0 = 1_700_000_000_000_i64;
        let mut baseline = BaselineProfileState::default();
        let mut tick = |offset: i64, display_off_confirmed| {
            engine.process_tick(
                &RawSensorTick {
                    ts: t0 + offset,
                    idle_sec: 60.0 + offset as f64 / 1000.0,
                    display_off_confirmed,
                    ..Default::default()
                },
                &base_snap(),
                &settings,
                &HashMap::new(),
                &mut baseline,
            ).automation.idle_status.unwrap()
        };

        assert_eq!(tick(0, false).stage, "monitor_off_pending_confirm");
        assert_eq!(tick(1_000, true).stage, "monitor_off_confirmed");
        assert_eq!(tick(10_000, true).pending_countdown.unwrap().remaining_sec, 120);
        for offset in (20_000..=120_000).step_by(10_000) {
            tick(offset, true);
        }
        assert_eq!(tick(121_000, true).pending_countdown.unwrap().remaining_sec, 9);
        let wake = tick(130_000, false);
        assert_eq!(wake.stage, "counting_to_monitor_off");
        assert!(wake.pending_countdown.is_none());
        let events = events.lock().unwrap();
        assert!(events.contains(&"countdown_toast:shutdown:120".into()));
        assert!(!events.contains(&"shutdown_nonforced".into()));
    }

    #[test]
    fn global_presentation_and_audio_only_gsmtc_do_not_hold_a_video_only_browser_rule() {
        let (ctl, events) = RecordingStubController::new();
        let mut engine = PowerAutomationEngine::new(Box::new(ctl));
        let mut settings = AppSettings::default();
        let policy = &mut settings.power_automation.idle_policy;
        policy.use_custom_policy = true;
        policy.profiles.default.monitor_off_min = 1;
        policy.keep_awake_apps.push(KeepAwakeAppRule {
            app_key: "opera".into(),
            enabled: true,
            allow_audio: false,
            allow_video: true,
            allow_presentation: true,
            ..Default::default()
        });
        let out = engine.process_tick(
            &RawSensorTick {
                ts: 1_700_000_000_000,
                idle_sec: 90.0,
                foreground_app_key: "opera".into(),
                presentation_mode_active: true,
                media_activity: vec![AppMediaActivitySample {
                    app_key: "opera".into(),
                    gsmtc_playing: true,
                    gsmtc_is_video: false,
                    window_visible: true,
                    ..Default::default()
                }],
                ..Default::default()
            },
            &base_snap(),
            &settings,
            &HashMap::new(),
            &mut BaselineProfileState::default(),
        );
        assert!(out.automation.idle_status.unwrap().display_blockers.is_empty());
        assert!(events.lock().unwrap().contains(&"monitor_off".into()));
    }

    #[test]
    fn ambiguous_workload_toggle_changes_idle_python_shutdown_but_preserves_workload_safety() {
        let cases = [
            ("python", 0.0, false, None),
            ("python", 0.0, true, Some("ambiguous_workload")),
            ("python", 15.0, false, Some("ai_workload")),
            ("python", 15.0, true, Some("ai_workload")),
            ("ffmpeg", 0.0, false, Some("ambiguous_workload")),
            ("ffmpeg", 0.0, true, Some("ambiguous_workload")),
        ];
        for (app_key, cpu_pct, protect_ambiguous, blocker_kind) in cases {
            let case = format!("{app_key}, CPU {cpu_pct}%, ambiguity protection {protect_ambiguous}");
            let (ctl, events) = RecordingStubController::new();
            let mut engine = PowerAutomationEngine::new(Box::new(ctl));
            let mut settings = AppSettings::default();
            let policy = &mut settings.power_automation.idle_policy;
            policy.use_custom_policy = true;
            policy.block_on_ambiguous_workload = protect_ambiguous;
            policy.profiles.default.monitor_off_min = 1;
            policy.profiles.default.shutdown_enabled = true;
            policy.profiles.default.shutdown_after_min = 2;
            policy.profiles.ai = policy.profiles.default.clone();

            let t0 = 1_700_000_000_000;
            let out = step_ticks(&mut engine, &settings, &base_snap(), t0, t0 + 180_000, |_, el| RawSensorTick {
                idle_sec: 60.0 + el,
                display_off_confirmed: el >= 20.0,
                apps: vec![AppLiveMetric {
                    app_key: app_key.into(),
                    name: app_key.into(),
                    cpu_pct,
                    ..Default::default()
                }],
                ..Default::default()
            });
            let status = out.automation.idle_status.unwrap();
            assert!(status.display_blockers.is_empty(), "{case}");
            let expected_events: &[&str] = if let Some(kind) = blocker_kind {
                assert_eq!(status.stage, "monitor_off_confirmed", "{case}");
                assert!(status.system_blockers.iter().any(|blocker| {
                    blocker.kind == kind && blocker.app_key.as_deref() == Some(app_key)
                }), "{case}");
                &["monitor_off"]
            } else {
                assert!(status.system_blockers.is_empty(), "{case}");
                &["monitor_off", "countdown_toast:shutdown:120", "shutdown_nonforced"]
            };
            assert_eq!(engine.mitigate_app(&format!("{app_key}.exe"), "freeze", 25.0, app_key), 0, "{case}");
            let events = events.lock().unwrap();
            assert_eq!(events.as_slice(), expected_events, "{case}");
        }
    }

    #[test]
    fn ac01_custom_stage_relative_7_12_37_waits_for_display_off_confirmed() {
        let (ctl, events) = RecordingStubController::new();
        let mut engine = PowerAutomationEngine::new(Box::new(ctl));
        let mut settings = AppSettings::default();
        settings.power_automation.idle_policy.use_custom_policy = true;
        settings.power_automation.idle_policy.profiles.default = StageProfileConfig {
            monitor_off_enabled: true,
            monitor_off_min: 7,
            sleep_enabled: true,
            sleep_after_min: 5, // 7 + 5 = 12 min
            shutdown_enabled: true,
            shutdown_after_min: 25, // 12 + 25 = 37 min (only when capability supported)
        };
        let s3_cap = SleepToShutdownCapability {
            supported: true,
            code: "supported_s3_rtc".into(),
            reason_vi: "Hỗ trợ S3".into(),
        };
        let snap = base_snap();
        let t0 = 1_700_000_000_000_i64;

        // Initial user activity at t0
        let _ = engine.process_tick(
            &RawSensorTick {
                ts: t0,
                idle_sec: 0.5,
                sleep_to_shutdown_capability: Some(s3_cap.clone()),
                ..Default::default()
            },
            &snap,
            &settings,
            &HashMap::new(),
            &mut BaselineProfileState::default(),
        );

        // Advance 7 min -> triggers monitor_off once
        let at_7m = step_ticks(&mut engine, &settings, &snap, t0, t0 + 7 * 60_000, |_, el| {
            RawSensorTick {
                idle_sec: 0.5 + el,
                display_off_confirmed: false,
                sleep_to_shutdown_capability: Some(s3_cap.clone()),
                ..Default::default()
            }
        });
        let st_7m = at_7m.automation.idle_status.as_ref().unwrap();
        assert_eq!(st_7m.derived_timeline.monitor_off_at_min, Some(7));
        assert_eq!(st_7m.derived_timeline.sleep_at_min, Some(12));
        assert_eq!(st_7m.derived_timeline.shutdown_at_min, Some(37));
        assert_eq!(st_7m.stage, "monitor_off_pending_confirm");
        assert!(events.lock().unwrap().contains(&"monitor_off".to_string()));

        // Wait another 6 min WITHOUT display_off_confirmed -> Stage 2 MUST NOT count or sleep!
        let unconf = step_ticks(
            &mut engine,
            &settings,
            &snap,
            t0 + 7 * 60_000,
            t0 + 13 * 60_000,
            |_, el| RawSensorTick {
                idle_sec: 420.5 + el,
                display_off_confirmed: false,
                sleep_to_shutdown_capability: Some(s3_cap.clone()),
                ..Default::default()
            },
        );
        assert_eq!(
            unconf.automation.idle_status.as_ref().unwrap().stage,
            "monitor_off_pending_confirm"
        );
        assert!(!events.lock().unwrap().contains(&"sleep".to_string()));

        // Confirm display off now -> Stage 2 starts full +5 min countdown (60s warning at +4m, sleep at +5m)
        let t_conf = t0 + 13 * 60_000 + 2_000;
        let conf = engine.process_tick(
            &RawSensorTick {
                ts: t_conf,
                idle_sec: 782.5,
                display_off_confirmed: true,
                sleep_to_shutdown_capability: Some(s3_cap.clone()),
                ..Default::default()
            },
            &snap,
            &settings,
            &HashMap::new(),
            &mut BaselineProfileState::default(),
        );
        assert_eq!(
            conf.automation.idle_status.as_ref().unwrap().stage,
            "monitor_off_confirmed"
        );

        let _ = step_ticks(
            &mut engine,
            &settings,
            &snap,
            t_conf,
            t_conf + 5 * 60_000,
            |_, el| RawSensorTick {
                idle_sec: 782.5 + el,
                display_off_confirmed: true,
                sleep_to_shutdown_capability: Some(s3_cap.clone()),
                ..Default::default()
            },
        );
        let evs = events.lock().unwrap().clone();
        assert!(evs.iter().any(|e| e.starts_with("countdown_toast:sleep:")));
        assert!(evs.contains(&"sleep".to_string()));
    }

    #[test]
    fn ac02_ac03_ac04_ac05_opera_and_spotify_media_rules_and_dot_counterexamples() {
        let (ctl, events) = RecordingStubController::new();
        let mut engine = PowerAutomationEngine::new(Box::new(ctl));
        let mut settings = AppSettings::default();
        settings.power_automation.idle_policy.use_custom_policy = true;
        settings.power_automation.idle_policy.profiles.default.monitor_off_min = 5;
        settings.power_automation.idle_policy.keep_awake_apps = vec![
            KeepAwakeAppRule {
                app_key: "opera".into(),
                name: "Opera GX".into(),
                exe_hint: "opera.exe".into(),
                enabled: true,
                allow_audio: true,
                allow_video: true,
                allow_presentation: false,
            },
            KeepAwakeAppRule {
                app_key: "spotify".into(),
                name: "Spotify".into(),
                exe_hint: "Spotify.exe".into(),
                enabled: true,
                allow_audio: true,
                allow_video: false,
                allow_presentation: false,
            },
        ];
        let snap = base_snap();
        let icons = HashMap::new();
        let mut bp = BaselineProfileState::default();
        let t0 = 1_700_010_000_000_i64;

        // AC-02: Opera GX unmuted audio > 0.0005 holds display awake via PowerRequestDisplayRequired
        let out_audio = engine.process_tick(
            &RawSensorTick {
                ts: t0,
                idle_sec: 600.0,
                foreground_app_key: "opera".into(),
                media_activity: vec![AppMediaActivitySample {
                    app_key: "opera".into(),
                    name: "Opera GX".into(),
                    audio_active: true,
                    audio_peak: 0.04,
                    audio_muted: false,
                    window_visible: true,
                    ..Default::default()
                }],
                ..Default::default()
            },
            &snap,
            &settings,
            &icons,
            &mut bp,
        );
        assert_eq!(
            out_audio.automation.idle_status.as_ref().unwrap().stage,
            "keeping_awake"
        );
        assert!(events.lock().unwrap().contains(&"keep_awake:true".to_string()));
        assert!(!events.lock().unwrap().contains(&"monitor_off".to_string()));

        // AC-03: Opera GX silent visible video (attributed per-PID decode >= 3%) holds display awake
        let out_vid = engine.process_tick(
            &RawSensorTick {
                ts: t0 + 2_000,
                idle_sec: 602.0,
                foreground_app_key: "opera".into(),
                media_activity: vec![AppMediaActivitySample {
                    app_key: "opera".into(),
                    name: "Opera GX".into(),
                    audio_active: false,
                    audio_peak: 0.0,
                    audio_muted: true,
                    window_visible: true,
                    video_decode_pct: 9.5,
                    video_decode_attributed: true,
                    ..Default::default()
                }],
                ..Default::default()
            },
            &snap,
            &settings,
            &icons,
            &mut bp,
        );
        assert_eq!(
            out_vid.automation.idle_status.as_ref().unwrap().stage,
            "keeping_awake"
        );

        // DOT Counterexample 1: Opera GX idle foreground while UNRELATED unselected VLC is decoding video
        // (global gpu_video_decode_pct = 30.0, Opera video_decode_attributed = false) -> MUST NOT keep display awake!
        let out_unrel = engine.process_tick(
            &RawSensorTick {
                ts: t0 + 4_000,
                idle_sec: 604.0,
                foreground_app_key: "opera".into(),
                gpu_video_decode_pct: 30.0,
                media_activity: vec![
                    AppMediaActivitySample {
                        app_key: "opera".into(),
                        name: "Opera GX".into(),
                        window_visible: true,
                        video_decode_pct: 0.0,
                        video_decode_attributed: false,
                        ..Default::default()
                    },
                    AppMediaActivitySample {
                        app_key: "vlc".into(),
                        name: "VLC Media Player".into(),
                        window_visible: true,
                        video_decode_pct: 30.0,
                        video_decode_attributed: true,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
            &snap,
            &settings,
            &icons,
            &mut bp,
        );
        assert_eq!(
            out_unrel.automation.idle_status.as_ref().unwrap().stage,
            "counting_to_monitor_off",
            "unrelated VLC decode or unattributed global decode must NEVER keep selected idle Opera awake"
        );
        assert!(events.lock().unwrap().contains(&"keep_awake:false".to_string()));

        // DOT Counterexample 2: Opera GX static F11 fullscreen (is_fullscreen_app = true,
        // presentation_mode_active = false, is_presentation_window = false) -> MUST NOT keep display awake!
        let mut settings_pres = settings.clone();
        settings_pres.power_automation.idle_policy.keep_awake_apps[0].allow_presentation = true;
        let out_f11 = engine.process_tick(
            &RawSensorTick {
                ts: t0 + 6_000,
                idle_sec: 606.0,
                foreground_app_key: "opera".into(),
                is_fullscreen_app: true,
                presentation_mode_active: false,
                media_activity: vec![AppMediaActivitySample {
                    app_key: "opera".into(),
                    name: "Opera GX".into(),
                    window_visible: true,
                    is_presentation_window: false,
                    ..Default::default()
                }],
                ..Default::default()
            },
            &snap,
            &settings_pres,
            &icons,
            &mut bp,
        );
        assert_eq!(
            out_f11.automation.idle_status.as_ref().unwrap().stage,
            "counting_to_monitor_off",
            "static F11 browser page must NOT keep display awake"
        );

        // AC-04: Muted + minimized video or paused Spotify MUST NOT hold display
        let out_muted_min = engine.process_tick(
            &RawSensorTick {
                ts: t0 + 8_000,
                idle_sec: 608.0,
                media_activity: vec![AppMediaActivitySample {
                    app_key: "opera".into(),
                    name: "Opera GX".into(),
                    audio_active: false,
                    audio_muted: true,
                    gsmtc_playing: true,
                    window_visible: false, // minimized!
                    video_decode_pct: 12.0,
                    video_decode_attributed: true,
                    ..Default::default()
                }],
                ..Default::default()
            },
            &snap,
            &settings,
            &icons,
            &mut bp,
        );
        assert_eq!(
            out_muted_min.automation.idle_status.as_ref().unwrap().stage,
            "counting_to_monitor_off"
        );

        // AC-05: Spotify minimized playing audio holds; pausing resets full 5-min (300s) countdown
        let out_sp_play = engine.process_tick(
            &RawSensorTick {
                ts: t0 + 10_000,
                idle_sec: 900.0,
                media_activity: vec![AppMediaActivitySample {
                    app_key: "spotify".into(),
                    name: "Spotify".into(),
                    audio_active: true,
                    audio_peak: 0.18,
                    audio_muted: false,
                    window_visible: false,
                    ..Default::default()
                }],
                ..Default::default()
            },
            &snap,
            &settings,
            &icons,
            &mut bp,
        );
        assert_eq!(
            out_sp_play.automation.idle_status.as_ref().unwrap().stage,
            "keeping_awake"
        );

        let out_sp_pause = engine.process_tick(
            &RawSensorTick {
                ts: t0 + 12_000,
                idle_sec: 902.0,
                media_activity: vec![AppMediaActivitySample {
                    app_key: "spotify".into(),
                    name: "Spotify".into(),
                    audio_active: false,
                    audio_peak: 0.0,
                    gsmtc_playing: false,
                    window_visible: false,
                    ..Default::default()
                }],
                ..Default::default()
            },
            &snap,
            &settings,
            &icons,
            &mut bp,
        );
        let st_pause = out_sp_pause.automation.idle_status.as_ref().unwrap();
        assert_eq!(st_pause.stage, "counting_to_monitor_off");
        assert_eq!(st_pause.seconds_until_next_action, Some(300));
    }

    #[test]
    fn ac06_ac07_powerpoint_holds_display_while_afk_fullscreen_game_turns_off_display_keeping_auto_boost() {
        let (ctl, events) = RecordingStubController::new();
        let mut engine = PowerAutomationEngine::new(Box::new(ctl));
        let mut settings = AppSettings::default();
        settings.power_automation.active_mode = "balanced".into();
        settings.power_automation.auto_game_boost = true;
        settings.power_automation.idle_policy.use_custom_policy = true;
        settings.power_automation.idle_policy.profiles.game.monitor_off_min = 3;
        let snap = base_snap();
        let icons = HashMap::new();
        let mut bp = BaselineProfileState::default();
        let t0 = 1_700_020_000_000_i64;

        // AC-06: PowerPoint `screenClass` slideshow holds display awake automatically
        let ppt = engine.process_tick(
            &RawSensorTick {
                ts: t0,
                idle_sec: 500.0,
                foreground_app_key: "powerpnt".into(),
                media_activity: vec![AppMediaActivitySample {
                    app_key: "powerpnt".into(),
                    name: "Microsoft PowerPoint".into(),
                    window_visible: true,
                    is_presentation_window: true,
                    ..Default::default()
                }],
                ..Default::default()
            },
            &snap,
            &settings,
            &icons,
            &mut bp,
        );
        assert_eq!(
            ppt.automation.idle_status.as_ref().unwrap().stage,
            "keeping_awake"
        );

        // AC-06 & AC-07: User plays Black Myth: Wukong fullscreen at 88% GPU, then goes AFK for 3 min.
        // Auto-Boost MUST activate and STAY ON (Max Hz / freedom), while monitor STILL turns off at 3 min!
        let mk_wukong = |ts: i64, idle_s: f64| RawSensorTick {
            ts,
            idle_sec: idle_s,
            user_active: idle_s < 60.0,
            foreground_app_key: "black-myth-wukong".into(),
            is_fullscreen_app: true,
            gpu_util_pct: 88.0,
            gpu_watts: 145.0,
            supported_refresh_rates: vec![60, 144, 180],
            current_refresh_hz: 180,
            apps: vec![AppLiveMetric {
                app_key: "black-myth-wukong".into(),
                name: "Black Myth: Wukong".into(),
                exe_name: "b1-Win64-Shipping.exe".into(),
                watts: 155.0,
                gpu_pct: 88.0,
                is_foreground: true,
                category: Some("game".into()),
                ..Default::default()
            }],
            ..Default::default()
        };

        let _ = engine.process_tick(&mk_wukong(t0 + 5_000, 0.5), &snap, &settings, &icons, &mut bp);
        let boosted = engine.process_tick(
            &mk_wukong(t0 + 11_000, 1.0),
            &snap,
            &settings,
            &icons,
            &mut bp,
        );
        assert!(boosted.automation.game_boost_active);

        // Go AFK for 3 full minutes with GPU still at 88%
        let afk_done = step_ticks(
            &mut engine,
            &settings,
            &snap,
            t0 + 11_000,
            t0 + 11_000 + 185_000,
            |ts, el| mk_wukong(ts, 1.0 + el),
        );
        assert!(
            afk_done.automation.game_boost_active,
            "Auto-Boost must remain active while game is running"
        );
        assert!(
            events.lock().unwrap().contains(&"monitor_off".to_string()),
            "Display must turn off on Game AFK despite high GPU utilization and Auto-Boost"
        );
    }

    #[test]
    fn ac08_ac09_schedule_oneshot_union_reset_and_manual_monitor_off_override() {
        let (ctl, events) = RecordingStubController::new();
        let mut engine = PowerAutomationEngine::new(Box::new(ctl));
        let mut settings = AppSettings::default();
        settings.power_automation.idle_policy.use_custom_policy = true;
        settings.power_automation.idle_policy.profiles.default.monitor_off_min = 4;

        // Pick a deterministic local timestamp at 23:30 so cross-midnight schedule 23:00 -> 00:30 is active
        let local_dt = Local
            .with_ymd_and_hms(2026, 5, 11, 23, 30, 0) // Monday 23:30
            .single()
            .unwrap();
        let t0 = local_dt.timestamp_millis();

        settings.power_automation.idle_policy.schedules = vec![
            KeepAwakeSchedule {
                id: "night1".into(),
                name: "Đọc tài liệu đêm".into(),
                enabled: true,
                start_time: "23:00".into(),
                end_time: "00:15".into(),
                days_of_week: vec![1], // Monday night -> Tuesday 00:15
            },
            KeepAwakeSchedule {
                id: "night2".into(),
                name: "Ôn thi khuya".into(),
                enabled: true,
                start_time: "23:50".into(),
                end_time: "00:30".into(),
                days_of_week: vec![1], // Overlaps and extends union to 00:30
            },
        ];
        settings.power_automation.idle_policy.one_shot_until_ms = Some(t0 + 20 * 60_000);
        settings.power_automation.idle_policy.one_shot_label = Some("Chép bài".into());

        let snap = base_snap();
        let icons = HashMap::new();
        let mut bp = BaselineProfileState::default();

        // Active during union window (Monday 23:30 and Tuesday 00:20 cross-midnight)
        let r_mon = engine.process_tick(
            &RawSensorTick {
                ts: t0,
                idle_sec: 800.0,
                ..Default::default()
            },
            &snap,
            &settings,
            &icons,
            &mut bp,
        );
        assert_eq!(
            r_mon.automation.idle_status.as_ref().unwrap().stage,
            "keeping_awake"
        );

        let t_tue_0020 = t0 + 50 * 60_000; // Tuesday 00:20 (oneshot expired, night2 still active)
        let r_tue = engine.process_tick(
            &RawSensorTick {
                ts: t_tue_0020,
                idle_sec: 3800.0,
                ..Default::default()
            },
            &snap,
            &settings,
            &icons,
            &mut bp,
        );
        assert_eq!(
            r_tue.automation.idle_status.as_ref().unwrap().stage,
            "keeping_awake"
        );

        // AC-09: User clicks "Tắt màn hình ngay" during active schedule -> overrides schedule & turns off!
        assert!(engine.trigger_manual_monitor_off(t_tue_0020 + 1_000, true));
        assert!(!events.lock().unwrap().contains(&"monitor_off".to_string()));
        assert!(engine.trigger_manual_monitor_off(t_tue_0020 + 1_000, false));
        assert!(events.lock().unwrap().contains(&"monitor_off".to_string()));
        assert!(events.lock().unwrap().contains(&"keep_awake:false".to_string()));

        let r_latched = engine.process_tick(
            &RawSensorTick {
                ts: t_tue_0020 + 3_000,
                idle_sec: 3803.0,
                display_off_confirmed: true,
                ..Default::default()
            },
            &snap,
            &settings,
            &icons,
            &mut bp,
        );
        assert_eq!(
            r_latched.automation.idle_status.as_ref().unwrap().stage,
            "monitor_off_confirmed",
            "manual monitor-off must stay latched over active schedule until user input"
        );

        // Real user input clears manual latch -> schedule resumes keeping display awake
        let r_wake = engine.process_tick(
            &RawSensorTick {
                ts: t_tue_0020 + 5_000,
                idle_sec: 0.4,
                ..Default::default()
            },
            &snap,
            &settings,
            &icons,
            &mut bp,
        );
        assert_eq!(
            r_wake.automation.idle_status.as_ref().unwrap().stage,
            "keeping_awake"
        );

        // At Tuesday 00:31 (after union expires), countdown resets to full 4 min (240s)
        let t_expired = t0 + 61 * 60_000;
        let r_exp = engine.process_tick(
            &RawSensorTick {
                ts: t_expired,
                idle_sec: 660.0,
                ..Default::default()
            },
            &snap,
            &settings,
            &icons,
            &mut bp,
        );
        let st_exp = r_exp.automation.idle_status.as_ref().unwrap();
        assert_eq!(st_exp.stage, "counting_to_monitor_off");
        assert_eq!(st_exp.seconds_until_next_action, Some(240));
    }

    #[test]
    fn ac10_ac11_render_ai_and_multiapp_dominance_allow_monitor_off_but_block_sleep_shutdown_and_freeze() {
        let (ctl, events) = RecordingStubController::new();
        let mut engine = PowerAutomationEngine::new(Box::new(ctl));
        let mut settings = AppSettings::default();
        settings.power_automation.active_mode = "ultra".into(); // Ultra tries Auto-Saver `freeze`!
        settings.power_automation.auto_saver_enabled = true;
        settings.power_automation.auto_saver_action = "freeze".into();
        settings.power_automation.protected_app_keys.clear();
        settings.power_automation.idle_policy.use_custom_policy = true;
        settings.power_automation.idle_policy.protect_unsaved_work = false;
        settings.power_automation.idle_policy.profiles.game = StageProfileConfig {
            monitor_off_enabled: true,
            monitor_off_min: 2,
            sleep_enabled: true,
            sleep_after_min: 2,
            shutdown_enabled: false,
            shutdown_after_min: 10,
        };
        settings.power_automation.idle_policy.profiles.ai = StageProfileConfig {
            monitor_off_enabled: true,
            monitor_off_min: 2,
            sleep_enabled: true,
            sleep_after_min: 2,
            shutdown_enabled: false,
            shutdown_after_min: 10,
        };

        let t0 = 1_700_030_000_000_i64;
        // AC-11: Foreground Game AFK + Background Ollama AI running simultaneously
        let mk_apps = |ollama_active: bool| {
            vec![
                AppLiveMetric {
                    app_key: "zenless-zone-zero".into(),
                    name: "Zenless Zone Zero".into(),
                    exe_name: "ZenlessZoneZero.exe".into(),
                    watts: 45.0,
                    gpu_pct: 30.0,
                    is_foreground: true,
                    category: Some("game".into()),
                    ..Default::default()
                },
                AppLiveMetric {
                    app_key: "ollama".into(),
                    name: "Ollama".into(),
                    exe_name: "ollama.exe".into(),
                    watts: if ollama_active { 65.0 } else { 9.0 },
                    cpu_pct: if ollama_active { 40.0 } else { 1.0 },
                    gpu_pct: if ollama_active { 50.0 } else { 0.0 },
                    is_foreground: false,
                    category: Some("dev".into()),
                    ..Default::default()
                },
                AppLiveMetric {
                    app_key: "blender".into(),
                    name: "Blender".into(),
                    exe_name: "blender.exe".into(),
                    watts: if ollama_active { 38.0 } else { 9.0 },
                    cpu_pct: if ollama_active { 25.0 } else { 1.0 },
                    gpu_pct: if ollama_active { 20.0 } else { 0.0 },
                    is_foreground: false,
                    category: Some("creative".into()),
                    ..Default::default()
                },
            ]
        };

        let mut snap = base_snap();
        snap.apps = mk_apps(true);
        snap.foreground_app_key = "zenless-zone-zero".into();

        // Advance 5 min AFK while Ollama + Blender are active -> Monitor turns off at 2m,
        // but Sleep and Auto-Saver `freeze` on ollama/blender MUST be blocked!
        let _ = engine.process_tick(
            &RawSensorTick {
                ts: t0,
                idle_sec: 0.5,
                foreground_app_key: "zenless-zone-zero".into(),
                apps: mk_apps(true),
                ..Default::default()
            },
            &snap,
            &settings,
            &HashMap::new(),
            &mut BaselineProfileState::default(),
        );
        let out_active = step_ticks(
            &mut engine,
            &settings,
            &snap,
            t0,
            t0 + 5 * 60_000,
            |_, el| RawSensorTick {
                idle_sec: 0.5 + el,
                display_off_confirmed: el >= 125.0,
                foreground_app_key: "zenless-zone-zero".into(),
                apps: mk_apps(true),
                ..Default::default()
            },
        );
        let evs = events.lock().unwrap().clone();
        assert!(evs.contains(&"monitor_off".to_string()));
        assert!(!evs.contains(&"sleep".to_string()));
        assert!(
            !evs.iter().any(|e| e.starts_with("freeze:ollama:") || e.starts_with("freeze:blender:")),
            "Auto-Saver must NEVER freeze active AI/Render apps: {evs:?}"
        );
        assert!(
            !out_active
                .automation
                .idle_status
                .as_ref()
                .unwrap()
                .system_blockers
                .is_empty()
        );

        // AC-10: Workload drops below threshold (e.g. Blender between frames, Ollama closed) ->
        // 120s ambiguous cooldown still blocks Sleep and Freeze!
        let blender_idle_apps = vec![AppLiveMetric {
            app_key: "blender".into(),
            name: "Blender".into(),
            exe_name: "blender.exe".into(),
            watts: 10.0,
            cpu_pct: 1.0,
            gpu_pct: 0.5,
            is_foreground: false,
            category: Some("creative".into()),
            ..Default::default()
        }];
        snap.apps = blender_idle_apps.clone();
        let t_cool = t0 + 5 * 60_000 + 60_000; // +60s into 120s cooldown
        let out_cool = engine.process_tick(
            &RawSensorTick {
                ts: t_cool,
                idle_sec: 360.5,
                display_off_confirmed: true,
                apps: blender_idle_apps,
                ..Default::default()
            },
            &snap,
            &settings,
            &HashMap::new(),
            &mut BaselineProfileState::default(),
        );
        assert!(
            out_cool
                .automation
                .idle_status
                .as_ref()
                .unwrap()
                .system_blockers
                .iter()
                .any(|b| b.kind == "ambiguous_workload"),
            "120s ambiguous workload hold must remain active"
        );
        assert!(!events.lock().unwrap().contains(&"sleep".to_string()));
    }

    #[test]
    fn ac12_ac13_skip_sleep_direct_shutdown_dry_run_and_cancel_snooze_user_input() {
        // Part A: Dry-run 7p -> skip sleep -> +30p = 37p records dry-run without calling controller
        {
            let (ctl, events) = RecordingStubController::new();
            let mut engine = PowerAutomationEngine::new(Box::new(ctl));
            let mut settings = AppSettings::default();
            settings.power_automation.idle_policy.use_custom_policy = true;
            settings.power_automation.idle_policy.dry_run = true;
            settings.power_automation.idle_policy.protect_unsaved_work = false;
            settings.power_automation.idle_policy.profiles.default = StageProfileConfig {
                monitor_off_enabled: true,
                monitor_off_min: 7,
                sleep_enabled: false,
                sleep_after_min: 20,
                shutdown_enabled: true,
                shutdown_after_min: 30,
            };
            let snap = base_snap();
            let t0 = 1_700_040_000_000_i64;
            let _ = engine.process_tick(
                &RawSensorTick {
                    ts: t0,
                    idle_sec: 0.5,
                    ..Default::default()
                },
                &snap,
                &settings,
                &HashMap::new(),
                &mut BaselineProfileState::default(),
            );
            let done = step_ticks(
                &mut engine,
                &settings,
                &snap,
                t0,
                t0 + 38 * 60_000,
                |_, el| RawSensorTick {
                    idle_sec: 0.5 + el,
                    display_off_confirmed: false, // dry-run auto-confirms virtual display off
                    ..Default::default()
                },
            );
            let st = done.automation.idle_status.as_ref().unwrap();
            assert_eq!(st.stage, "completed_dry_run");
            assert!(st
                .last_dry_run_event_vi
                .as_deref()
                .unwrap_or("")
                .contains("shutdown.exe /s /t 0"));
            let evs = events.lock().unwrap().clone();
            assert!(!evs.contains(&"monitor_off".to_string()));
            assert!(!evs.contains(&"shutdown_nonforced".to_string()));
        }

        // Part B: Live mock controller 7p -> +30p = 37p with snooze 15m, cancel, and user input abort
        {
            let (ctl, events) = RecordingStubController::new();
            let mut engine = PowerAutomationEngine::new(Box::new(ctl));
            let mut settings = AppSettings::default();
            settings.power_automation.idle_policy.use_custom_policy = true;
            settings.power_automation.idle_policy.dry_run = false;
            settings.power_automation.idle_policy.protect_unsaved_work = false;
            settings.power_automation.idle_policy.profiles.default = StageProfileConfig {
                monitor_off_enabled: true,
                monitor_off_min: 7,
                sleep_enabled: false,
                sleep_after_min: 20,
                shutdown_enabled: true,
                shutdown_after_min: 30,
            };
            let snap = base_snap();
            let t0 = 1_700_050_000_000_i64;
            let _ = engine.process_tick(
                &RawSensorTick {
                    ts: t0,
                    idle_sec: 0.5,
                    ..Default::default()
                },
                &snap,
                &settings,
                &HashMap::new(),
                &mut BaselineProfileState::default(),
            );
            // Reach 7m monitor off + confirm at 7m10s + advance 28m into 120s shutdown countdown (35m10s)
            let at_cd = step_ticks(
                &mut engine,
                &settings,
                &snap,
                t0,
                t0 + 35 * 60_000 + 10_000,
                |_, el| RawSensorTick {
                    idle_sec: 0.5 + el,
                    display_off_confirmed: el >= 425.0,
                    ..Default::default()
                },
            );
            let st_cd = at_cd.automation.idle_status.as_ref().unwrap();
            assert_eq!(st_cd.stage, "countdown_shutdown");
            assert_eq!(
                st_cd
                    .pending_countdown
                    .as_ref()
                    .map(|p| p.command_preview.as_str()),
                Some("shutdown.exe /s /t 0")
            );

            // Snooze 15 min -> pushes deadline by +15m
            assert!(engine.snooze_power_countdown(15));
            let after_snooze = step_ticks(
                &mut engine,
                &settings,
                &snap,
                t0 + 35 * 60_000 + 10_000,
                t0 + 38 * 60_000,
                |_, el| RawSensorTick {
                    idle_sec: 2110.5 + el,
                    display_off_confirmed: true,
                    ..Default::default()
                },
            );
            assert_eq!(
                after_snooze.automation.idle_status.as_ref().unwrap().stage,
                "monitor_off_confirmed"
            );
            assert!(!events
                .lock()
                .unwrap()
                .contains(&"shutdown_nonforced".to_string()));

            // Re-enter 120s countdown after snoozed window, then Cancel for this idle episode
            let re_cd = step_ticks(
                &mut engine,
                &settings,
                &snap,
                t0 + 38 * 60_000,
                t0 + 50 * 60_000 + 20_000,
                |_, el| RawSensorTick {
                    idle_sec: 2280.5 + el,
                    display_off_confirmed: true,
                    ..Default::default()
                },
            );
            assert_eq!(
                re_cd.automation.idle_status.as_ref().unwrap().stage,
                "countdown_shutdown"
            );
            assert!(engine.cancel_power_countdown());

            let post_cancel = step_ticks(
                &mut engine,
                &settings,
                &snap,
                t0 + 50 * 60_000 + 20_000,
                t0 + 55 * 60_000,
                |_, el| RawSensorTick {
                    idle_sec: 3020.5 + el,
                    display_off_confirmed: true,
                    ..Default::default()
                },
            );
            assert!(!events
                .lock()
                .unwrap()
                .contains(&"shutdown_nonforced".to_string()));
            assert_eq!(
                post_cancel
                    .automation
                    .idle_status
                    .as_ref()
                    .unwrap()
                    .next_action,
                None
            );
        }
    }

    #[test]
    fn ac14_s0ix_capability_blocks_sleep_to_shutdown_and_wake_or_clock_jump_never_blind_shuts_down() {
        let (ctl, events) = RecordingStubController::new();
        let mut engine = PowerAutomationEngine::new(Box::new(ctl));
        let mut settings = AppSettings::default();
        settings.power_automation.idle_policy.use_custom_policy = true;
        settings.power_automation.idle_policy.protect_unsaved_work = false;
        settings.power_automation.idle_policy.profiles.default = StageProfileConfig {
            monitor_off_enabled: true,
            monitor_off_min: 1,
            sleep_enabled: true,
            sleep_after_min: 2,
            shutdown_enabled: true,
            shutdown_after_min: 5,
        };
        let s0ix = SleepToShutdownCapability {
            supported: false,
            code: "unsupported_modern_standby_s0ix".into(),
            reason_vi: "Modern Standby (S0ix) không hỗ trợ đánh thức sang Tắt máy".into(),
        };
        let snap = base_snap();
        let icons = HashMap::new();
        let mut bp = BaselineProfileState::default();
        let t0 = 1_700_060_000_000_i64;

        let out = engine.process_tick(
            &RawSensorTick {
                ts: t0,
                idle_sec: 10.0,
                sleep_to_shutdown_capability: Some(s0ix.clone()),
                ..Default::default()
            },
            &snap,
            &settings,
            &icons,
            &mut bp,
        );
        let st = out.automation.idle_status.as_ref().unwrap();
        assert_eq!(st.derived_timeline.shutdown_at_min, None);
        assert!(st.system_blockers.iter().any(|b| b.kind == "capability"));

        // Now test skip-sleep direct shutdown with a sudden +2 hour wake gap and -30s backward NTP jump
        settings.power_automation.idle_policy.profiles.default.sleep_enabled = false;
        let _ = step_ticks(
            &mut engine,
            &settings,
            &snap,
            t0,
            t0 + 2 * 60_000,
            |_, el| RawSensorTick {
                idle_sec: 10.0 + el,
                display_off_confirmed: el >= 65.0,
                sleep_to_shutdown_capability: Some(s0ix.clone()),
                ..Default::default()
            },
        );
        // Jump clock forward by +2 hours in a single tick (simulating OS wake from manual sleep)
        let t_wake = t0 + 2 * 3_600_000;
        let wake_out = engine.process_tick(
            &RawSensorTick {
                ts: t_wake,
                idle_sec: 7200.0,
                display_off_confirmed: false,
                sleep_to_shutdown_capability: Some(s0ix.clone()),
                ..Default::default()
            },
            &snap,
            &settings,
            &icons,
            &mut bp,
        );
        assert!(
            !events
                .lock()
                .unwrap()
                .contains(&"shutdown_nonforced".to_string()),
            "wake gap > 25s must NEVER blind-fire shutdown"
        );
        assert_eq!(
            wake_out.automation.idle_status.as_ref().unwrap().stage,
            "counting_to_monitor_off"
        );

        // Negative clock jump (-30s) must also re-anchor safely without firing
        let back_out = engine.process_tick(
            &RawSensorTick {
                ts: t_wake - 30_000,
                idle_sec: 7205.0,
                sleep_to_shutdown_capability: Some(s0ix),
                ..Default::default()
            },
            &snap,
            &settings,
            &icons,
            &mut bp,
        );
        assert!(!events
            .lock()
            .unwrap()
            .contains(&"shutdown_nonforced".to_string()));
        assert_eq!(
            back_out.automation.idle_status.as_ref().unwrap().stage,
            "counting_to_monitor_off"
        );
    }

    #[test]
    fn ac15_sqlite_temp_dir_upgrades_legacy_settings_persists_idle_policy_and_preserve_safe_defaults() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "wattpulse-ac15-{}-{}",
            std::process::id(),
            Local::now().timestamp_nanos_opt().unwrap_or(1)
        ));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).unwrap();

        // 1. Seed a legacy settings.json WITHOUT `idlePolicy`
        let legacy_json = serde_json::json!({
            "tariffMode": "evn-6-tier",
            "fixedRateVnd": 3333.0,
            "powerAutomation": {
                "activeMode": "eco",
                "allowRefreshRateSwitch": false,
                "autoMonitorOffEnabled": true,
                "autoSleepInUltra": false
            }
        });
        std::fs::write(
            tmp_dir.join("settings.json"),
            serde_json::to_string_pretty(&legacy_json).unwrap(),
        )
        .unwrap();

        let expired_ts = Local::now().timestamp_millis() - 60_000;

        {
            let mut store = EnergyStore::open(&tmp_dir).expect("open legacy temp EnergyStore");
            assert_eq!(store.settings().tariff_mode, "evn-6-tier");
            assert_eq!(store.settings().power_automation.active_mode, "eco");
            assert!(!store.settings().power_automation.allow_refresh_rate_switch);

            // Safe defaults on upgrade: sleep & shutdown disabled in all profiles
            let profs = &store.settings().power_automation.idle_policy.profiles;
            assert!(!profs.default.sleep_enabled);
            assert!(!profs.default.shutdown_enabled);
            assert!(!profs.game.sleep_enabled);
            assert!(!profs.game.shutdown_enabled);

            // Update idlePolicy via partial JSON patch (including an expired one-shot)
            let saved = store.update_settings_from_value(serde_json::json!({
                "powerAutomation": {
                    "idlePolicy": {
                        "useCustomPolicy": true,
                        "oneShotUntilMs": expired_ts,
                        "oneShotLabel": "Hết hạn",
                        "keepAwakeApps": [{
                            "appKey": "opera",
                            "name": "Opera GX",
                            "exeHint": "opera.exe",
                            "enabled": true,
                            "allowAudio": true,
                            "allowVideo": true,
                            "allowPresentation": false
                        }],
                        "profiles": {
                            "default": {
                                "monitorOffEnabled": true,
                                "monitorOffMin": 7,
                                "sleepEnabled": false,
                                "sleepAfterMin": 20,
                                "shutdownEnabled": true,
                                "shutdownAfterMin": 30
                            }
                        }
                    }
                }
            }));
            assert!(saved.power_automation.idle_policy.use_custom_policy);
            assert_eq!(
                saved
                    .power_automation
                    .idle_policy
                    .profiles
                    .default
                    .monitor_off_min,
                7
            );
            store.flush();
        }

        // 2. Reopen store (simulating app restart) + run startup expired-oneshot cleanup
        {
            let mut store = EnergyStore::open(&tmp_dir).expect("reopen temp EnergyStore");
            assert_eq!(store.settings().tariff_mode, "evn-6-tier");
            assert!(!store.settings().power_automation.allow_refresh_rate_switch);
            assert!(store.settings().power_automation.idle_policy.use_custom_policy);
            assert_eq!(
                store.settings().power_automation.idle_policy.keep_awake_apps.len(),
                1
            );
            assert_eq!(
                store.settings().power_automation.idle_policy.keep_awake_apps[0].app_key,
                "opera"
            );
            assert_eq!(
                store
                    .settings()
                    .power_automation
                    .idle_policy
                    .profiles
                    .default
                    .shutdown_after_min,
                30
            );

            let now_ms = Local::now().timestamp_millis();
            if store
                .settings()
                .power_automation
                .idle_policy
                .one_shot_until_ms
                .is_some_and(|u| u <= now_ms)
            {
                let pol = &mut store.settings_mut().power_automation.idle_policy;
                pol.one_shot_until_ms = None;
                pol.one_shot_label = None;
                store.save_settings();
            }
            assert!(store
                .settings()
                .power_automation
                .idle_policy
                .one_shot_until_ms
                .is_none());
            assert!(store
                .settings()
                .power_automation
                .idle_policy
                .one_shot_label
                .is_none());
        }

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}

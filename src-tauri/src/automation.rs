use chrono::{Datelike, Local};
use std::collections::{HashMap, HashSet};
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
use std::process::Command;

use crate::app_catalog::{canonicalize_app_identity, is_app_protected};
use crate::savings::{
    classify_workload_bucket, evaluate_tick_savings, observe_baseline_sample, observe_setup_sample,
    workload_bucket_label, MitigatedAppDeltaInput, SavingsEvalInput, TelemetryPoint,
    TickSavingsEvaluation,
};
use crate::tariff::{
    compute_budget_progress, days_in_month, estimate_monthly_vnd_for_watts, resolve_mode_target_hz,
};
use crate::types::{
    ActiveAlertItem, AppSettings, AutomationLiveState, AutomationLogItem, BaselineProfileState,
    BudgetProgressSummary, CalibrationRecord, DetectedWasteApp, LiveSnapshot, RawSensorTick,
};

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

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

pub trait SystemController: Send + Sync {
    fn set_power_plan(&self, plan: &str) -> bool;
    fn set_refresh_rate(&self, hz: u32) -> Option<u32>;
    fn set_app_eco(&self, app_key: &str, enable: bool) -> usize;
    fn set_app_freeze(&self, app_key: &str, freeze: bool) -> usize;
    fn trigger_monitor_off(&self) -> bool;
    fn trigger_sleep(&self) -> bool;
    fn send_toast(
        &self,
        title: &str,
        body: &str,
        alert_id: Option<&str>,
        reminder_min: u32,
        mode_label: &str,
    );
}

pub struct WindowsSystemController;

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
    fn send_toast(
        &self,
        title: &str,
        body: &str,
        alert_id: Option<&str>,
        reminder_min: u32,
        mode_label: &str,
    ) {
        send_native_notification(title, body, alert_id, reminder_min, mode_label);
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

#[cfg(target_os = "windows")]
pub fn send_native_notification(
    title: &str,
    body: &str,
    alert_id: Option<&str>,
    reminder_min: u32,
    mode_label: &str,
) {
    send_windows_native_toast(title, body, alert_id, reminder_min, mode_label);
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
        "WattPulse · Chế độ {} · nhắc lại mỗi {}p nếu chưa Dismiss",
        mode_label, reminder_min
    ));

    let actions_xml = if let Some(aid) = alert_id {
        let dismiss_uri = format!("wattpulse://dismiss/{}", url_encode_simple(aid));
        format!(
            "<actions>\
               <action content=\"Mở WattPulse\" activationType=\"protocol\" arguments=\"wattpulse://open\"/>\
               <action content=\"Dismiss (Không nhắc nữa)\" activationType=\"protocol\" arguments=\"{}\"/>\
             </actions>",
            xml_escape(&dismiss_uri)
        )
    } else {
        "<actions><action content=\"Mở WattPulse\" activationType=\"protocol\" arguments=\"wattpulse://open\"/></actions>".to_string()
    };

    let toast_xml = format!(
        "<toast activationType=\"protocol\" launch=\"wattpulse://open\">\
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
    sleep_triggered_for_idle: bool,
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
            sleep_triggered_for_idle: false,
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
        let key = app_key.to_lowercase();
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

    pub fn dismiss_alert(&mut self, alert_id: &str) {
        let clean = alert_id.trim();
        if clean.is_empty() {
            return;
        }
        let prev = self.active_alerts.remove(clean);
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
        let mode_label = get_mode_meta(mode).name;
        let title = "WattPulse — Thử thông báo (có nút Dismiss)";
        let body = format!(
            "Bấm \"Dismiss (Không nhắc nữa)\" để tắt hẳn thông báo này. Nếu không bấm, WattPulse sẽ nhắc lại sau {interval_min} phút."
        );
        self.active_alerts.insert(
            "test-alert".into(),
            ActiveAlertItem {
                id: "test-alert".into(),
                title: title.into(),
                body: body.clone(),
                severity: "warning".into(),
                reminder_interval_min: interval_min,
                last_sent_ts: now_ms,
                next_remind_ts: now_ms + (interval_min as i64) * 60_000,
                send_count: 1,
            },
        );
        self.ctl
            .send_toast(title, &body, Some("test-alert"), interval_min, mode_label);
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
                to_mitigate.push((k.clone(), act.into(), v.last_watts, v.name.clone()));
            }
        }
        detected_waste.sort_by(|a, b| {
            b.monthly_vnd_impact
                .partial_cmp(&a.monthly_vnd_impact)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        for (k, act, w, name) in to_mitigate {
            self.mitigate_app(&k, &act, w, &name);
            if settings.budget.notify_enabled && settings.budget.notify_waste_vampire {
                self.trigger_repeating_alert(
                    &format!("vampire:{k}"),
                    &format!("WattPulse tự tiết kiệm từ {name}"),
                    &format!(
                        "{name} chạy nền ăn {w:.1} W. Đã tự {} để giảm tiền điện.",
                        if act == "freeze" {
                            "tạm đóng băng (0 W)"
                        } else {
                            "bật Windows Efficiency Mode"
                        }
                    ),
                    "warning",
                    now_ms,
                    settings,
                    &effective_mode,
                );
            }
        }

        // 4. AFK Waste + Auto Monitor Off + Optional Ultra Sleep
        if raw.idle_sec < 15.0 {
            self.monitor_turned_off_for_idle = false;
            self.sleep_triggered_for_idle = false;
        } else if raw.idle_sec >= 180.0 && snap.display_watts > 5.0 {
            self.afk_waste_wh_today += (snap.wall_watts * dt_sec) / 3600.0;
        }

        if pa.auto_monitor_off_enabled
            && !self.monitor_turned_off_for_idle
            && !self.boost_active
            && raw.gpu_util_pct < 25.0
        {
            if let Some(afk_min) = eff_meta.afk_monitor_off_min {
                if raw.idle_sec >= (afk_min * 60) as f64 {
                    self.monitor_turned_off_for_idle = true;
                    self.trigger_monitor_off();
                }
            }
        }

        if effective_mode == "ultra"
            && pa.auto_sleep_in_ultra
            && !self.sleep_triggered_for_idle
            && raw.gpu_util_pct < 15.0
        {
            if let Some(sleep_min) = eff_meta.afk_sleep_min {
                if raw.idle_sec >= (sleep_min * 60) as f64 {
                    self.sleep_triggered_for_idle = true;
                    self.add_log(
                        "display",
                        format!("AFK quá {sleep_min} phút — chuyển máy sang chế độ Sleep"),
                    );
                    self.ctl.trigger_sleep();
                }
            }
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
                observe_baseline_sample(baseline_profile, bucket_now, Some(&snap.foreground_app_key), sample);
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
                let t = test_item.title.clone();
                let b = test_item.body.clone();
                self.ctl
                    .send_toast(&t, &b, Some("test-alert"), iv, get_mode_meta(&effective_mode).name);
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
        let mode_label = get_mode_meta(effective_mode).name;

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
            self.ctl
                .send_toast(title, body, Some(id), interval_min, mode_label);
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
        self.ctl
            .send_toast(title, body, Some(id), interval_min, mode_label);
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
            self.active_alerts.remove("daily80");
            self.trigger_repeating_alert(
                "daily100",
                "WattPulse: Đã vượt định mức điện hôm nay!",
                &format!(
                    "Hôm nay đã dùng {:.0} ₫ / hạn mức {:.0} ₫ ({:.2} kWh).",
                    b.today_spent_vnd, b.daily_cap_vnd, b.today_spent_kwh
                ),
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
                "WattPulse: Đã dùng 80% định mức điện hôm nay",
                &format!(
                    "Hiện tại {:.0} ₫ / {:.0} ₫ mục tiêu ngày.",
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
                "WattPulse: Đã vượt giới hạn giờ dùng máy hôm nay",
                &format!(
                    "PC đã hoạt động {:.1} giờ (vượt mức {:.1} giờ/ngày).",
                    b.today_active_sec / 3600.0,
                    cfg.daily_time_cap_hours
                ),
                "critical",
                now_ms,
                settings,
                effective_mode,
            );
        }

        if cfg.notify_monthly_and_tier && b.month_pct >= 80.0 {
            self.trigger_repeating_alert(
                "month80",
                "WattPulse: Tiền điện tháng đã chạm 80% mục tiêu",
                &format!(
                    "Tháng này đã tiêu {:.0} ₫ / mục tiêu {:.0} ₫.",
                    b.month_spent_vnd, b.monthly_goal_vnd
                ),
                if b.month_pct >= 100.0 { "critical" } else { "warning" },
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
                        &format!("WattPulse: Còn {kwh_left:.1} kWh là lên {next_lbl}"),
                        "Hãy bật chế độ Tiết kiệm để giữ đơn giá điện ở bậc thấp hơn.",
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
        fn send_toast(&self, _: &str, _: &str, _: Option<&str>, _: u32, _: &str) {}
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
}

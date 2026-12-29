#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app_catalog;
mod automation;
mod db;
mod enterprise;
mod hud;
#[allow(dead_code)]
mod idle_policy;
mod media_activity;
mod savings;
mod secret_store;
mod sensors;
mod sleep;
mod smart_plug;
mod srum;
mod tariff;
#[cfg(target_os = "windows")]
mod thermal;
mod types;

#[cfg(target_os = "windows")]
use std::ffi::OsString;
#[cfg(target_os = "windows")]
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use chrono::Local;
use serde::Serialize;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_dialog::DialogExt;

#[cfg(target_os = "windows")]
use windows::core::PCWSTR;
#[cfg(target_os = "windows")]
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ,
};

use automation::{get_mode_meta, PowerAutomationEngine, WindowsSystemController};
use db::EnergyStore;
use enterprise::{
    apply_policy_to_settings, build_heartbeat_payload, enroll_with_server, normalize_server_url,
    send_heartbeat, unenroll_with_server, EnrollRequest, EnterpriseActionResult, UnenrollRequest,
};
use hud::{HudEvent, HudRenderData, HudSceneTracker, NativeHudHandle};
use sensors::TelemetryCollector;
use smart_plug::{poll_smart_plug, to_live_status, SmartPlugTestResult};
use types::{
    AppSettings, CalibrationRecord, HudPosition, IdleAutomationLiveStatus, InitialStatePayload,
    LiveSnapshot, RawSensorTick, SmartPlugLiveStatus, SmartPlugSettings, TaskManagerSyncStatus,
};

struct AppCore {
    store: EnergyStore,
    automation: PowerAutomationEngine,
    hud_scene: HudSceneTracker,
    last_gpu_encode_pct: f64,
    latest_raw_tick: Option<RawSensorTick>,
    latest_snapshot: Option<LiveSnapshot>,
    latest_smart_plug: Option<SmartPlugLiveStatus>,
}

impl AppCore {
    fn build_hud(&self) -> HudRenderData {
        build_hud_render_data(
            self.store.settings(),
            self.latest_snapshot.as_ref(),
            &self.hud_scene,
            self.last_gpu_encode_pct,
        )
    }

    fn publish_idle_status(&mut self, app: &AppHandle, now_ms: i64) {
        let (Some(raw), Some(snapshot)) = (&self.latest_raw_tick, &mut self.latest_snapshot) else {
            return;
        };
        let Some(auto) = &mut snapshot.automation else { return };
        auto.idle_status = Some(self.automation.run_idle_rule_diagnostic(raw, self.store.settings(), now_ms));
        let mut snapshot = snapshot.clone();
        self.store.strip_sent_icons_from_snapshot(&mut snapshot);
        let _ = app.emit("wattpulse:tick", &snapshot);
    }

    fn update_keep_awake_oneshot(
        &mut self,
        app: &AppHandle,
        now_ms: i64,
        duration_min: Option<u32>,
        until_ms: Option<i64>,
        label: Option<String>,
    ) -> AppSettings {
        apply_keep_awake_oneshot_mutation(
            &mut self.store.settings_mut().power_automation.idle_policy,
            now_ms, duration_min, until_ms, label,
        );
        self.store.save_settings();
        let saved = self.store.settings().clone();
        emit_settings(&app, &saved);
        self.publish_idle_status(app, now_ms);
        saved
    }

    fn respond_to_countdown(&mut self, app: &AppHandle, snooze_min: Option<u32>) -> bool {
        let ok = match snooze_min {
            Some(minutes) => self.automation.snooze_power_countdown(minutes),
            None => self.automation.cancel_power_countdown(),
        };
        if ok {
            self.publish_idle_status(app, Local::now().timestamp_millis());
        }
        ok
    }

    fn apply_user_power_mode(&mut self, mode: &str) -> (AppSettings, HudRenderData, Option<LiveSnapshot>) {
        self.store.settings_mut().power_automation.active_mode = mode.to_string();
        self.store.save_settings();
        let settings_clone = self.store.settings().clone();
        let cancelled_boost = self.automation.apply_manual_mode(mode, &settings_clone);
        let plan = self.automation.active_power_plan().to_string();
        let hz = self.automation.current_refresh_hz();
        self.hud_scene
            .on_manual_mode_change(mode, cancelled_boost, &plan, hz);

        // Immediately sync latest_snapshot so Dashboard top bar & HUD reflect the change with 0ms lag
        if let Some(ref mut snap) = self.latest_snapshot {
            if let Some(ref mut auto) = snap.automation {
                auto.active_mode = mode.to_string();
                auto.effective_mode = mode.to_string();
                auto.game_boost_active = false;
                auto.boost_reason = None;
                auto.active_power_plan = plan;
                auto.current_refresh_hz = hz;
                auto.hud_scene = Some(self.hud_scene.current_scene().as_str().to_string());
                auto.hud_scene_app_name = Some(self.hud_scene.current_app_name().to_string());
                auto.hud_preview_id = None;
            }
        }

        let hd = self.build_hud();
        let snap_for_emit = self.latest_snapshot.clone().map(|mut s| {
            self.store.strip_sent_icons_from_snapshot(&mut s);
            s
        });
        (settings_clone, hd, snap_for_emit)
    }
}

struct EnterpriseGateState {
    active: bool,
    generation: u64,
}

struct EnterpriseNetGate {
    // Lock ordering invariant: ALWAYS acquire `core` BEFORE `state` (never `core` inside `state`).
    // `send_lock` serializes outbound Enterprise request admission so opt-out prevents any queued
    // request from starting after opt-out commits, without blocking `opt_out` on network I/O.
    state: Mutex<EnterpriseGateState>,
    send_lock: Mutex<()>,
}

impl EnterpriseNetGate {
    fn new(active: bool, generation: u64) -> Self {
        Self {
            state: Mutex::new(EnterpriseGateState { active, generation }),
            send_lock: Mutex::new(()),
        }
    }

    fn set_state(&self, active: bool, generation: u64) {
        if let Ok(mut g) = self.state.lock() {
            g.active = active;
            g.generation = generation;
        }
    }

    fn is_admitted(&self, expected_gen: u64) -> bool {
        self.state
            .lock()
            .map(|g| g.active && g.generation == expected_gen)
            .unwrap_or(false)
    }

    fn admit_and_send<T, F>(&self, expected_gen: u64, f: F) -> Result<T, String>
    where
        F: FnOnce() -> Result<T, String>,
    {
        let _send_guard = self
            .send_lock
            .lock()
            .map_err(|_| "Enterprise send gate poisoned".to_string())?;
        if !self.is_admitted(expected_gen) {
            return Err("Yêu cầu Enterprise đã bị hủy do người dùng đã ngừng kết nối cục bộ.".into());
        }
        f()
    }

    fn admit_pre_enroll<T, F>(&self, expected_gen: u64, f: F) -> Result<T, String>
    where
        F: FnOnce() -> Result<T, String>,
    {
        let _send_guard = self
            .send_lock
            .lock()
            .map_err(|_| "Enterprise send gate poisoned".to_string())?;
        let valid = self
            .state
            .lock()
            .map(|g| !g.active && g.generation == expected_gen)
            .unwrap_or(false);
        if !valid {
            return Err("Yêu cầu kích hoạt Enterprise đã bị hủy do trạng thái cục bộ đã thay đổi.".into());
        }
        f()
    }
}

fn finalize_post_enroll_result(store: &EnergyStore, enroll_gen: u64) -> EnterpriseActionResult {
    let current = redact_settings_from_store(store);
    if store.enterprise_generation() != enroll_gen
        || store.settings().enterprise.app_mode != "enterprise_employee"
    {
        return EnterpriseActionResult {
            ok: false,
            settings: Some(current),
            error: Some(
                "Kích hoạt đã bị hủy bởi thao tác ngừng kết nối hoặc đổi chế độ cục bộ."
                    .into(),
            ),
            requires_totp: None,
        };
    }
    EnterpriseActionResult {
        ok: true,
        settings: Some(current),
        error: None,
        requires_totp: None,
    }
}

struct SharedState {
    core: Arc<Mutex<AppCore>>,
    ent_gate: Arc<EnterpriseNetGate>,
    hud: Arc<NativeHudHandle>,
    quitting: Arc<AtomicBool>,
    dashboard_open: Arc<AtomicBool>,
}

#[cfg(target_os = "windows")]
fn to_wide(s: &str) -> Vec<u16> {
    OsString::from(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn wattpulse_data_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        // Keep 100% identical data path `%APPDATA%\wattpulse\data` so existing history migrates automatically!
        if let Ok(appdata) = std::env::var("APPDATA") {
            return PathBuf::from(appdata).join("wattpulse").join("data");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("wattpulse")
                .join("data");
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            if !xdg.trim().is_empty() {
                return PathBuf::from(xdg).join("wattpulse").join("data");
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("wattpulse")
                .join("data");
        }
    }
    PathBuf::from("data")
}

#[cfg(target_os = "windows")]
fn reg_set_sz(subkey: &str, value_name: &str, value: &str) {
    unsafe {
        let sub_w = to_wide(subkey);
        let mut hkey = HKEY::default();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub_w.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
        .is_ok()
        {
            let name_w = to_wide(value_name);
            let val_w = to_wide(value);
            let bytes = std::slice::from_raw_parts(val_w.as_ptr() as *const u8, val_w.len() * 2);
            let _ = RegSetValueExW(hkey, PCWSTR(name_w.as_ptr()), 0, REG_SZ, Some(bytes));
            let _ = RegCloseKey(hkey);
        }
    }
}

#[cfg(target_os = "windows")]
fn reg_delete_value(subkey: &str, value_name: &str) {
    unsafe {
        let sub_w = to_wide(subkey);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub_w.as_ptr()),
            0,
            KEY_WRITE,
            &mut hkey,
        )
        .is_ok()
        {
            let name_w = to_wide(value_name);
            let _ = RegDeleteValueW(hkey, PCWSTR(name_w.as_ptr()));
            let _ = RegCloseKey(hkey);
        }
    }
}

const LEGACY_ELECTRON_STARTUP_VALUES: &[&str] = &[
    "electron.app.WattPulse",
    "com.wattpulse.pcenergy",
];

#[cfg(target_os = "windows")]
fn sync_startup(enabled: bool) {
    let run_key = r"Software\Microsoft\Windows\CurrentVersion\Run";
    let approved_key = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

    // Always scrub stale Electron autostart entries so Windows never launches
    // a duplicate legacy Electron HUD alongside the native Rust WattPulse HUD.
    for legacy in LEGACY_ELECTRON_STARTUP_VALUES {
        reg_delete_value(run_key, legacy);
        reg_delete_value(approved_key, legacy);
    }

    if enabled {
        if let Ok(exe) = std::env::current_exe() {
            let cmd = format!("\"{}\" --autostart", exe.to_string_lossy());
            reg_set_sz(run_key, "WattPulse", &cmd);
        }
    } else {
        reg_delete_value(run_key, "WattPulse");
    }
}

#[cfg(target_os = "linux")]
fn sync_startup(enabled: bool) {
    let Some(home) = std::env::var("HOME").ok() else {
        return;
    };
    let dir = PathBuf::from(home).join(".config").join("autostart");
    let desktop_file = dir.join("wattpulse.desktop");
    if enabled {
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::fs::create_dir_all(&dir);
            let body = format!(
                "[Desktop Entry]\nType=Application\nName=WattPulse\nExec=\"{}\" --autostart\nX-GNOME-Autostart-enabled=true\n",
                exe.to_string_lossy()
            );
            let _ = std::fs::write(&desktop_file, body);
        }
    } else {
        let _ = std::fs::remove_file(&desktop_file);
    }
}

#[cfg(target_os = "macos")]
fn sync_startup(enabled: bool) {
    let Some(home) = std::env::var("HOME").ok() else {
        return;
    };
    let dir = PathBuf::from(home).join("Library").join("LaunchAgents");
    let plist_file = dir.join("com.wattpulse.pcenergy.plist");
    if enabled {
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::fs::create_dir_all(&dir);
            let body = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n<key>Label</key><string>com.wattpulse.pcenergy</string>\n<key>ProgramArguments</key><array><string>{}</string><string>--autostart</string></array>\n<key>RunAtLoad</key><true/>\n</dict></plist>\n",
                exe.to_string_lossy()
            );
            let _ = std::fs::write(&plist_file, body);
        }
    } else {
        let _ = std::fs::remove_file(&plist_file);
    }
}

#[cfg(target_os = "windows")]
fn register_protocol_and_aumid() {
    if let Ok(exe) = std::env::current_exe() {
        let exe_s = exe.to_string_lossy().into_owned();
        // Register wattpulse:// protocol for Windows 11 Toast Dismiss button
        reg_set_sz(r"Software\Classes\wattpulse", "", "URL:WattPulse Protocol");
        reg_set_sz(r"Software\Classes\wattpulse", "URL Protocol", "");
        reg_set_sz(
            r"Software\Classes\wattpulse\shell\open\command",
            "",
            &format!("\"{exe_s}\" \"%1\""),
        );
        // Register AUMID so WinRT ToastNotification displays WattPulse cleanly
        reg_set_sz(
            r"Software\Classes\AppUserModelId\com.wattpulse.pcenergy",
            "DisplayName",
            "WattPulse",
        );
    }
}

#[cfg(not(target_os = "windows"))]
fn register_protocol_and_aumid() {}

fn short_plan_label_for_hud(plan: &str) -> &'static str {
    match plan {
        "high" => "High Perf",
        "saver" => "Power Saver",
        _ => "Balanced",
    }
}

fn build_hud_render_data(
    settings: &AppSettings,
    snap: Option<&LiveSnapshot>,
    hud_scene: &HudSceneTracker,
    gpu_encode_pct: f64,
) -> HudRenderData {
    let mode_id = snap
        .and_then(|s| s.automation.as_ref().map(|a| a.effective_mode.as_str()))
        .unwrap_or(settings.power_automation.active_mode.as_str());
    let mode_meta = get_mode_meta(mode_id);
    let plan_raw = snap
        .and_then(|s| s.automation.as_ref().map(|a| a.active_power_plan.as_str()))
        .unwrap_or(mode_meta.windows_plan);
    let refresh_hz = snap
        .and_then(|s| s.automation.as_ref().map(|a| a.current_refresh_hz))
        .unwrap_or(60);
    let scene = hud_scene.current_scene();
    let app_name = hud_scene.current_app_name();

    let mut d = HudRenderData {
        visible: settings.hud_visible,
        expanded: settings.hud_expanded,
        click_through: settings.hud_click_through,
        light_theme: settings.theme == "light",
        idle_opacity: settings.hud_idle_opacity,
        active_opacity: settings.hud_opacity,
        width: settings.hud_width.clamp(340, 540),
        saved_pos: settings.hud_position.as_ref().map(|p| (p.x, p.y)),
        scene,
        scene_app_name: app_name.to_string(),
        mascot: hud::HudMascot::for_scene(scene, hud_scene.preview_mode().unwrap_or(mode_id), app_name),
        mode_label: mode_meta.name.to_string(),
        auto_boost_active: snap
            .and_then(|s| s.automation.as_ref().map(|a| a.game_boost_active))
            .unwrap_or(false),
        boost_reason: snap
            .and_then(|s| s.automation.as_ref().and_then(|a| a.boost_reason.clone())),
        power_plan_label: short_plan_label_for_hud(plan_raw).to_string(),
        refresh_hz,
        banner: hud_scene.latest_banner().cloned(),
        gpu_encode_pct,
        ..Default::default()
    };

    if let Some(s) = snap {
        d.wall_watts = s.wall_watts;
        d.cpu_watts = s.cpu_watts;
        d.cpu_util_pct = s.cpu_util_pct;
        d.cpu_temp_c = s.cpu_temp_c;
        d.gpu_watts = s.gpu_watts;
        d.gpu_util_pct = s.gpu_util_pct;
        d.gpu_temp_c = s.gpu_temp_c;
        d.ram_used_gb = s.ram_used_gb;
        d.ram_total_gb = s.ram_total_gb;
        d.today_kwh = s.today_kwh;
        d.today_vnd = s.today_cost_vnd;
        d.month_kwh = s.month_kwh;
        d.month_vnd = s.month_cost_vnd;
        d.cycle_label = s.billing_cycle_label.clone();
        d.cat_compute = s.category_watts.compute;
        d.cat_display = s.category_watts.display;
        d.cat_peripheral = s.category_watts.peripheral;
        d.cat_system = s.category_watts.system;
        if let Some(b) = &s.budget {
            d.budget_status = b.status.clone();
        }
        if let Some(sav) = &s.savings {
            d.saved_watts_now = sav.saved_watts_now;
            d.baseline_wall_watts = sav.baseline_wall_watts_now;
            d.today_saved_kwh = sav.today_saved_kwh;
            d.today_saved_vnd = sav.today_saved_vnd;
            d.month_saved_kwh = sav.month_saved_kwh;
            d.month_saved_vnd = sav.month_saved_vnd;
        }
        if let Some(top) = s.apps.first() {
            d.top_app_name = top.name.clone();
            d.top_app_watts = top.watts;
        }
    }
    d
}

// Lean & stable WebView2 browser flags:
// - No artificial V8 heap cap (old --max-old-space-size=96 caused renderer OOM crashes).
// - Disables Chromium GPU process (~300+ MB NVIDIA D3D11 private commit + GPU wakeups/wattage)
//   while omitting --disable-software-rasterizer and keeping CalculateNativeWinOcclusion enabled
//   so Skia stays stable and auto-throttles when covered/minimized.
// - Disables unused browser background services (extensions, sync, component updater, SmartScreen, pings).
const LEAN_WEBVIEW2_ARGS: &str = "--disable-gpu --disable-gpu-compositing --renderer-process-limit=1 --disable-extensions --disable-sync --disable-background-networking --disable-component-update --disable-features=msSmartScreenProtection,BackForwardCache,MediaRouter,OptimizationHints,Translate --no-pings";
const HISTORY_EMIT_INTERVAL_SECS: u64 = 20;

/// Opens (or focuses) the React WebView2 Dashboard ON DEMAND!
/// Uses lean, stable WebView2 args, and when user closes to tray,
/// destroys WebView2 and cleans up any lingering WattPulse-owned WebView2 child processes
/// so background RAM drops right back to ~35 MB with 0 WebView2 processes!
fn open_or_focus_dashboard(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        return;
    }

    if let Some(st) = app.try_state::<SharedState>() {
        st.dashboard_open.store(true, Ordering::Relaxed);
    }

    let mut builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("WattPulse — Giám sát & Tiết kiệm điện PC")
        .inner_size(1260.0, 820.0)
        .min_inner_size(980.0, 660.0)
        .decorations(false)
        .center()
        .visible(true);

    #[cfg(target_os = "windows")]
    {
        builder = builder.additional_browser_args(LEAN_WEBVIEW2_ARGS);
    }

    if let Ok(win) = builder.build() {
        let app_clone = app.clone();
        win.on_window_event(move |ev| {
            if let WindowEvent::Destroyed = ev {
                let dash_flag = app_clone
                    .try_state::<SharedState>()
                    .map(|st| {
                        st.dashboard_open.store(false, Ordering::Relaxed);
                        if let Ok(mut c) = st.core.lock() {
                            c.store.clear_sent_icon_keys();
                        }
                        st.dashboard_open.clone()
                    });
                sensors::trim_working_set();
                // After a brief grace window for WebView2 graceful shutdown, reap any lingering
                // msedgewebview2.exe strictly belonging to WattPulse's own PID tree.
                thread::spawn(move || {
                    thread::sleep(Duration::from_millis(1600));
                    let still_closed = dash_flag
                        .map(|f| !f.load(Ordering::Relaxed))
                        .unwrap_or(true);
                    if still_closed {
                        sensors::cleanup_own_webview2_children();
                    }
                });
            }
        });
    }
}

fn handle_protocol_args(app: &AppHandle, args: &[String]) {
    for raw in args {
        let low = raw.to_lowercase();
        if let Some(idx) = low.find("wattpulse://") {
            let uri = &raw[idx + "wattpulse://".len()..];
            let trimmed = uri.trim_matches(|c| c == '"' || c == '/');
            if let Some(rest) = trimmed.strip_prefix("dismiss/") {
                let alert_id = url_decode_simple(rest);
                if let Some(st) = app.try_state::<SharedState>() {
                    let saved = if let Ok(mut core) = st.core.lock() {
                        core.automation.dismiss_alert(&alert_id);
                        if alert_id != "test-alert"
                            && !core
                                .store
                                .settings()
                                .budget
                                .dismissed_alert_ids
                                .contains(&alert_id)
                        {
                            core.store
                                .settings_mut()
                                .budget
                                .dismissed_alert_ids
                                .push(alert_id);
                            core.store.save_settings();
                        }
                        Some(core.store.settings().clone())
                    } else {
                        None
                    };
                    if let Some(s) = saved {
                        emit_settings(&app, &s);
                    }
                }
            } else if trimmed.eq_ignore_ascii_case("cancel-power") {
                if let Some(st) = app.try_state::<SharedState>() {
                    if let Ok(mut core) = st.core.lock() {
                        core.respond_to_countdown(app, None);
                    }
                }
            } else if trimmed.eq_ignore_ascii_case("snooze-power") {
                if let Some(st) = app.try_state::<SharedState>() {
                    if let Ok(mut core) = st.core.lock() {
                        core.respond_to_countdown(app, Some(idle_policy::DEFAULT_SNOOZE_MIN));
                    }
                }
            } else if trimmed.starts_with("open") {
                open_or_focus_dashboard(app);
            }
        }
    }
}

fn url_decode_simple(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(b) = u8::from_str_radix(hex, 16) {
                    out.push(b);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ============================================================================
// Tauri v2 Commands (1:1 parity with src/lib/bridge.ts)
// ============================================================================

fn redact_settings_for_ui(settings: &AppSettings) -> AppSettings {
    let mut out = settings.clone();
    let has_secret = out
        .smart_plug
        .password
        .as_deref()
        .is_some_and(|p| !p.trim().is_empty())
        || out.smart_plug.has_password == Some(true);
    out.smart_plug.password = None;
    out.smart_plug.has_password = Some(has_secret);
    out
}

fn redact_settings_from_store(store: &EnergyStore) -> AppSettings {
    let mut out = redact_settings_for_ui(store.settings());
    out.smart_plug.has_password = Some(store.has_smart_plug_secret());
    out
}

fn emit_settings(app: &AppHandle, settings: &AppSettings) {
    let _ = app.emit("wattpulse:settings", &redact_settings_for_ui(settings));
}

#[tauri::command]
fn get_initial_state(state: tauri::State<'_, SharedState>) -> Result<InitialStatePayload, String> {
    let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
    let history = core.store.build_initial_history_payload();
    let mut snapshot = core.latest_snapshot.clone();
    if let Some(ref mut snap) = snapshot {
        core.store.strip_sent_icons_from_snapshot(snap);
    }
    Ok(InitialStatePayload {
        settings: redact_settings_from_store(&core.store),
        snapshot,
        history,
    })
}

#[tauri::command]
fn update_settings(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
    patch: serde_json::Value,
) -> Result<AppSettings, String> {
    let startup_changed = patch.get("launchAtStartup").is_some();
    let (saved, hud_data) = {
        let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
        let saved = merge_dashboard_settings_checked(&mut core.store, patch)?;
        let hud_data = core.build_hud();
        let ui_snap = redact_settings_from_store(&core.store);
        let _ = app.emit("wattpulse:settings", &ui_snap);
        (saved, hud_data)
    };
    if startup_changed {
        sync_startup(saved.launch_at_startup);
    }
    state.hud.update(hud_data);
    Ok(redact_settings_for_ui(&saved))
}

fn merge_dashboard_settings_checked(
    store: &mut EnergyStore,
    mut patch: serde_json::Value,
) -> Result<AppSettings, String> {
    // Only the dedicated timer command and tray own the current one-shot deadline.
    if let Some(idle) = patch
        .pointer_mut("/powerAutomation/idlePolicy")
        .and_then(|value| value.as_object_mut())
    {
        idle.remove("oneShotUntilMs");
        idle.remove("oneShotLabel");
    }
    store.update_settings_from_value_checked(patch)
}

#[cfg(test)]
fn merge_dashboard_settings(store: &mut EnergyStore, patch: serde_json::Value) -> AppSettings {
    merge_dashboard_settings_checked(store, patch).unwrap_or_else(|_| store.settings().clone())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ModeResult {
    ok: bool,
    mode: String,
}

#[tauri::command]
fn apply_power_mode(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
    mode: String,
) -> Result<ModeResult, String> {
    let (saved, hud_data, snap_emit) = {
        let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
        core.apply_user_power_mode(&mode)
    };
    state.hud.update(hud_data);
    emit_settings(&app, &saved);
    if let Some(s) = snap_emit {
        let _ = app.emit("wattpulse:tick", &s);
    }
    Ok(ModeResult { ok: true, mode })
}

#[tauri::command]
fn preview_hud_scene(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
    scene: String,
) -> Result<OkResult, String> {
    let (hud_data, snapshot) = {
        let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
        let now_ms = Local::now().timestamp_millis();
        let mode_id = core.store.settings().power_automation.active_mode.clone();
        let plan = core.automation.active_power_plan().to_string();
        let hz = core.automation.current_refresh_hz();
        let AppCore { latest_snapshot, hud_scene, .. } = &mut *core;
        if matches!(scene.as_str(), "balanced" | "freedom" | "eco" | "ultra") {
            hud_scene.preview_power_art(&scene, now_ms);
        } else {
            let apps = latest_snapshot.as_ref().map(|s| s.apps.as_slice()).unwrap_or_default();
            let (target, top_app) = hud::scene::preview_target(&scene, apps);
            hud_scene.trigger_preview(target, now_ms, &mode_id, &plan, hz, top_app);
        }
        if let Some(auto) = latest_snapshot.as_mut().and_then(|s| s.automation.as_mut()) {
            auto.hud_scene = Some(hud_scene.current_scene().as_str().into());
            auto.hud_scene_app_name = Some(hud_scene.current_app_name().into());
            auto.hud_preview_id = hud_scene.preview_id().map(str::to_owned);
        }
        let mut snapshot = latest_snapshot.clone();
        if let Some(s) = &mut snapshot {
            core.store.strip_sent_icons_from_snapshot(s);
        }
        (core.build_hud(), snapshot)
    };
    state.hud.update(hud_data);
    if let Some(s) = snapshot {
        let _ = app.emit("wattpulse:tick", &s);
    }
    Ok(OkResult { ok: true })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MitigateResult {
    ok: bool,
    affected: usize,
}

#[tauri::command]
fn mitigate_app(
    state: tauri::State<'_, SharedState>,
    app_key: String,
    action: String,
) -> Result<MitigateResult, String> {
    let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
    let (live_w, name) = core
        .latest_snapshot
        .as_ref()
        .and_then(|s| s.apps.iter().find(|a| a.app_key.eq_ignore_ascii_case(&app_key)))
        .map(|a| (a.watts, a.name.clone()))
        .unwrap_or((15.0, app_key.clone()));
    let affected = core.automation.mitigate_app(&app_key, &action, live_w, &name);
    Ok(MitigateResult { ok: affected > 0 || action == "restore", affected })
}

#[tauri::command]
fn toggle_protect_app(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
    app_key: String,
) -> Result<AppSettings, String> {
    let saved = {
        let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
        let low = app_key.to_lowercase();
        let list = &mut core.store.settings_mut().power_automation.protected_app_keys;
        if let Some(pos) = list.iter().position(|k| k.eq_ignore_ascii_case(&low)) {
            list.remove(pos);
        } else {
            list.push(low);
        }
        core.store.save_settings();
        core.store.settings().clone()
    };
    let snap = redact_settings_for_ui(&saved);
    emit_settings(&app, &snap);
    Ok(snap)
}

#[tauri::command]
fn toggle_boost_app(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
    app_key: String,
) -> Result<AppSettings, String> {
    let saved = {
        let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
        let low = app_key.to_lowercase();
        let list = &mut core.store.settings_mut().power_automation.custom_boost_app_keys;
        if let Some(pos) = list.iter().position(|k| k.eq_ignore_ascii_case(&low)) {
            list.remove(pos);
        } else {
            list.push(low);
        }
        core.store.save_settings();
        core.store.settings().clone()
    };
    let snap = redact_settings_for_ui(&saved);
    emit_settings(&app, &snap);
    Ok(snap)
}

#[tauri::command]
fn test_smart_plug(state: tauri::State<'_, SharedState>, mut cfg: SmartPlugSettings) -> SmartPlugTestResult {
    let caller_pw_empty = cfg.password.as_deref().unwrap_or("").trim().is_empty();
    if let Ok(core) = state.core.lock() {
        if let Some(err) = core.store.smart_plug_secret_error() {
            return SmartPlugTestResult {
                ok: false,
                watts: None,
                voltage_v: None,
                current_a: None,
                energy_kwh: None,
                energy_counter_kind: None,
                month_energy_kwh: None,
                provider_label: None,
                error: Some(format!("Kho bí mật ổ cắm đang bị khóa/lỗi ({err}); hãy nhập lại hoặc xóa thông tin xác thực.")),
            };
        }
        if caller_pw_empty && (cfg.has_password == Some(true) || core.store.has_smart_plug_secret()) {
            let saved = &core.store.settings().smart_plug;
            if smart_plug::canonical_smart_plug_target(&cfg)
                == smart_plug::canonical_smart_plug_target(saved)
            {
                cfg.password = saved.password.clone();
            } else if cfg.has_password == Some(true) {
                return SmartPlugTestResult {
                    ok: false,
                    watts: None,
                    voltage_v: None,
                    current_a: None,
                    energy_kwh: None,
                    energy_counter_kind: None,
                    month_energy_kwh: None,
                    provider_label: None,
                    error: Some("Bạn đã thay đổi địa chỉ/cổng/tài khoản ổ cắm. Hãy nhập lại mật khẩu/token cho điểm đích mới.".into()),
                };
            }
        }
    }
    poll_smart_plug(&cfg)
}

#[derive(Serialize)]
struct OkResult {
    ok: bool,
}

fn apply_keep_awake_oneshot_mutation(
    policy: &mut types::IdleAutomationPolicy,
    now_ms: i64,
    duration_min: Option<u32>,
    until_ms: Option<i64>,
    label: Option<String>,
) {
    if duration_min.unwrap_or(0) == 0 && until_ms.is_none() {
        policy.one_shot_until_ms = None;
        policy.one_shot_label = None;
        return;
    }
    let resolved_until = if let Some(u) = until_ms {
        if u <= now_ms {
            policy.one_shot_until_ms = None;
            policy.one_shot_label = None;
            return;
        }
        u
    } else {
        let mins = duration_min.unwrap_or(30).clamp(1, 1440) as i64;
        now_ms + mins * 60_000
    };
    policy.one_shot_until_ms = Some(resolved_until);
    policy.one_shot_label = label
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
}

#[tauri::command]
fn trigger_monitor_off(state: tauri::State<'_, SharedState>) -> Result<OkResult, String> {
    let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
    let dry_run = core.store.settings().power_automation.idle_policy.dry_run;
    let ok = core
        .automation
        .trigger_manual_monitor_off(Local::now().timestamp_millis(), dry_run);
    Ok(OkResult { ok })
}

#[tauri::command]
fn set_keep_awake_oneshot(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
    duration_min: Option<u32>,
    until_ms: Option<i64>,
    label: Option<String>,
) -> Result<AppSettings, String> {
    let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
    let saved = core.update_keep_awake_oneshot(&app, Local::now().timestamp_millis(), duration_min, until_ms, label);
    Ok(redact_settings_for_ui(&saved))
}

#[tauri::command]
fn cancel_power_countdown(app: AppHandle, state: tauri::State<'_, SharedState>) -> Result<OkResult, String> {
    let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
    let ok = core.respond_to_countdown(&app, None);
    Ok(OkResult { ok })
}

#[tauri::command]
fn snooze_power_countdown(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
    minutes: Option<u32>,
) -> Result<OkResult, String> {
    let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
    let mins = minutes.unwrap_or(idle_policy::DEFAULT_SNOOZE_MIN);
    let ok = core.respond_to_countdown(&app, Some(mins));
    Ok(OkResult { ok })
}

#[tauri::command]
fn run_idle_rule_diagnostic(
    state: tauri::State<'_, SharedState>,
) -> Result<IdleAutomationLiveStatus, String> {
    let core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
    let now_ms = Local::now().timestamp_millis();
    let mut raw = core.latest_raw_tick.clone().unwrap_or_default();
    if raw.sleep_to_shutdown_capability.is_none() {
        raw.sleep_to_shutdown_capability =
            Some(media_activity::probe_sleep_to_shutdown_capability());
    }
    Ok(core
        .automation
        .run_idle_rule_diagnostic(&raw, core.store.settings(), now_ms))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CalibrationCmdResult {
    ok: bool,
    record: Option<CalibrationRecord>,
    error: Option<String>,
}

#[tauri::command]
async fn run_baseline_calibration(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
) -> Result<CalibrationCmdResult, String> {
    let core_arc = state.core.clone();
    let app_clone = app.clone();

    tauri::async_runtime::spawn_blocking(move || {
        let (orig_mode, compare_mode, settings_snapshot) = {
            let mut core = match core_arc.lock() {
                Ok(g) => g,
                Err(_) => {
                    return CalibrationCmdResult {
                        ok: false,
                        record: None,
                        error: Some("Lock error".into()),
                    }
                }
            };
            if core.automation.calibrating {
                return CalibrationCmdResult {
                    ok: false,
                    record: None,
                    error: Some("Đang đo đối chuẩn, vui lòng chờ hoàn tất...".into()),
                };
            }
            let orig = core.store.settings().power_automation.active_mode.clone();
            let comp = if orig == "freedom" { "eco".to_string() } else { orig.clone() };
            let settings_c = core.store.settings().clone();
            core.automation.calibrating = true;
            core.automation.calibration_phase = 1;
            core.automation.calibration_step_label =
                "Bước 1/2: Đang đo nền không setup (Tự do · Max Hz)...".into();
            core.automation.calib_freedom_watts.clear();
            core.automation.calib_setup_watts.clear();
            core.automation.calib_app_key.clear();
            core.automation.calib_app_name.clear();
            core.automation
                .apply_mode("freedom", &settings_c, Some("Đo đối chuẩn thực tế (Bước 1/2)"));
            (orig, comp, settings_c)
        };

        thread::sleep(Duration::from_secs(6));

        {
            if let Ok(mut core) = core_arc.lock() {
                let comp_label = automation::get_mode_meta(&compare_mode).name;
                core.automation.calibration_phase = 2;
                core.automation.calibration_step_label =
                    format!("Bước 2/2: Đang đo chế độ {comp_label} cùng cảnh...");
                core.automation.apply_mode(
                    &compare_mode,
                    &settings_snapshot,
                    Some("Đo đối chuẩn thực tế (Bước 2/2)"),
                );
            }
        }

        thread::sleep(Duration::from_secs(6));

        let (res, hist_opt) = {
            let mut core = match core_arc.lock() {
                Ok(g) => g,
                Err(_) => {
                    return CalibrationCmdResult {
                        ok: false,
                        record: None,
                        error: Some("Lock error".into()),
                    }
                }
            };
            if orig_mode == "freedom" {
                core.automation.apply_mode(
                    "freedom",
                    &settings_snapshot,
                    Some("Hoàn tất đo đối chuẩn · Trả về Tự do"),
                );
            }
            let rec = core.automation.finish_calibration_record(&compare_mode);
            core.automation.calibrating = false;
            core.automation.calibration_phase = 0;
            core.automation.calibration_step_label.clear();

            if let Some(ref r) = rec {
                core.store.baseline_profile_mut().last_calibration = Some(r.clone());
                core.store.flush();
                let h = core.store.build_incremental_history_payload();
                (
                    CalibrationCmdResult {
                        ok: true,
                        record: rec,
                        error: None,
                    },
                    Some(h),
                )
            } else {
                (
                    CalibrationCmdResult {
                        ok: false,
                        record: None,
                        error: Some("Chưa thu đủ mẫu cảm biến trong lúc đo, hãy thử lại.".into()),
                    },
                    None,
                )
            }
        };

        if let Some(h) = hist_opt {
            let _ = app_clone.emit("wattpulse:history", &h);
        }
        res
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn send_test_notification(state: tauri::State<'_, SharedState>) -> Result<OkResult, String> {
    let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
    let settings_c = core.store.settings().clone();
    core.automation.send_test_notification(&settings_c);
    Ok(OkResult { ok: true })
}

#[tauri::command]
fn dismiss_alert(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
    alert_id: String,
) -> Result<AppSettings, String> {
    let saved = {
        let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
        core.automation.dismiss_alert(&alert_id);
        if alert_id != "test-alert"
            && !core
                .store
                .settings()
                .budget
                .dismissed_alert_ids
                .contains(&alert_id)
        {
            core.store
                .settings_mut()
                .budget
                .dismissed_alert_ids
                .push(alert_id);
            core.store.save_settings();
        }
        core.store.settings().clone()
    };
    let snap = redact_settings_for_ui(&saved);
    emit_settings(&app, &snap);
    Ok(snap)
}

#[tauri::command]
fn restore_dismissed_alerts(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
) -> Result<AppSettings, String> {
    let saved = {
        let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
        core.automation.restore_dismissed_alerts();
        core.store.settings_mut().budget.dismissed_alert_ids.clear();
        core.store.save_settings();
        core.store.settings().clone()
    };
    let snap = redact_settings_for_ui(&saved);
    emit_settings(&app, &snap);
    Ok(snap)
}

#[tauri::command]
async fn sync_task_manager_quick(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
) -> Result<TaskManagerSyncStatus, String> {
    let core_arc = state.core.clone();
    let app_clone = app.clone();

    tauri::async_runtime::spawn_blocking(move || {
        let default_ac = core_arc
            .lock()
            .ok()
            .map(|c| c.store.last_power_context().1)
            .unwrap_or(true);
        let mut payload = srum::collect_windows_eventlog_backfill(30, default_ac);
        payload.app_icons = sensors::harvest_muicache_icons();

        let (status, hist) = {
            let mut core = core_arc.lock().map_err(|_| "lock poisoned".to_string())?;
            let wall_w = core
                .latest_snapshot
                .as_ref()
                .map(|s| s.wall_watts)
                .unwrap_or(135.0);
            let cat_w = core
                .latest_snapshot
                .as_ref()
                .map(|s| s.category_watts.clone())
                .unwrap_or_default();
            let status = core.store.apply_windows_backfill(&payload, wall_w, &cat_w);
            let hist = core.store.build_incremental_history_payload();
            (status, hist)
        };
        let _ = app_clone.emit("wattpulse:history", &hist);
        Ok::<TaskManagerSyncStatus, String>(status)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SrumCmdResult {
    ok: bool,
    status: Option<TaskManagerSyncStatus>,
    error: Option<String>,
}

#[tauri::command]
async fn sync_task_manager_srum(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
) -> Result<SrumCmdResult, String> {
    let core_arc = state.core.clone();
    let app_clone = app.clone();

    tauri::async_runtime::spawn_blocking(move || match srum::run_elevated_srum_export() {
        Ok(parsed) => {
            let (status, hist) = {
                let mut core = match core_arc.lock() {
                    Ok(g) => g,
                    Err(_) => {
                        return SrumCmdResult {
                            ok: false,
                            status: None,
                            error: Some("Lock error".into()),
                        }
                    }
                };
                let wall_w = core
                    .latest_snapshot
                    .as_ref()
                    .map(|s| s.wall_watts)
                    .unwrap_or(135.0);
                let status = core.store.apply_srum_records(&parsed, wall_w);
                let hist = core.store.build_incremental_history_payload();
                (status, hist)
            };
            let _ = app_clone.emit("wattpulse:history", &hist);
            SrumCmdResult {
                ok: true,
                status: Some(status),
                error: None,
            }
        }
        Err(err) => SrumCmdResult {
            ok: false,
            status: None,
            error: Some(err),
        },
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn open_dashboard(app: AppHandle) {
    open_or_focus_dashboard(&app);
}

#[tauri::command]
fn toggle_hud(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
    visible: Option<bool>,
) -> Result<bool, String> {
    let (saved, hud_data) = {
        let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
        let next = visible.unwrap_or(!core.store.settings().hud_visible);
        core.store.settings_mut().hud_visible = next;
        core.store.save_settings();
        let s = core.store.settings().clone();
        let hd = core.build_hud();
        (s, hd)
    };
    state.hud.update(hud_data);
    emit_settings(&app, &saved);
    Ok(saved.hud_visible)
}

#[tauri::command]
fn snap_hud_top_right(app: AppHandle, state: tauri::State<'_, SharedState>) -> Result<(), String> {
    let (saved, hud_data) = {
        let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
        core.store.settings_mut().hud_position = None;
        core.store.save_settings();
        let s = core.store.settings().clone();
        let hd = core.build_hud();
        (s, hd)
    };
    state.hud.update(hud_data);
    state.hud.snap_top_right();
    emit_settings(&app, &saved);
    Ok(())
}

#[tauri::command]
fn set_hud_awake(state: tauri::State<'_, SharedState>, awake: bool) {
    state.hud.set_awake(awake);
}

#[tauri::command]
fn hud_drag_start(state: tauri::State<'_, SharedState>) {
    state.hud.start_drag();
}

#[tauri::command]
fn hud_drag_end(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
    moved: bool,
) -> Result<Option<HudPosition>, String> {
    if !moved {
        return Ok(None);
    }
    let Some((x, y)) = state.hud.finish_drag() else {
        return Ok(None);
    };
    let pos = HudPosition { x, y };
    let (saved, hud_data) = {
        let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
        core.store.settings_mut().hud_position = Some(pos.clone());
        core.store.save_settings();
        let s = core.store.settings().clone();
        let hd = core.build_hud();
        (s, hd)
    };
    state.hud.update(hud_data);
    emit_settings(&app, &saved);
    Ok(Some(pos))
}

#[tauri::command]
fn set_hud_width(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
    width: i32,
) -> Result<i32, String> {
    let clamped = width.clamp(340, 540);
    let (saved, hud_data) = {
        let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
        core.store.settings_mut().hud_width = clamped;
        core.store.save_settings();
        let s = core.store.settings().clone();
        let hd = core.build_hud();
        (s, hd)
    };
    state.hud.update(hud_data);
    emit_settings(&app, &saved);
    Ok(clamped)
}

#[tauri::command]
fn set_hud_click_through(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
    enabled: bool,
) -> Result<(), String> {
    let (saved, hud_data) = {
        let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
        core.store.settings_mut().hud_click_through = enabled;
        core.store.save_settings();
        let s = core.store.settings().clone();
        let hd = core.build_hud();
        (s, hd)
    };
    state.hud.update(hud_data);
    emit_settings(&app, &saved);
    Ok(())
}

#[tauri::command]
fn set_hud_expanded(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
    expanded: bool,
) -> Result<(), String> {
    let (saved, hud_data) = {
        let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
        core.store.settings_mut().hud_expanded = expanded;
        core.store.save_settings();
        let s = core.store.settings().clone();
        let hd = core.build_hud();
        (s, hd)
    };
    state.hud.update(hud_data);
    emit_settings(&app, &saved);
    Ok(())
}

#[tauri::command]
fn window_minimize(app: AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.minimize();
    }
}

#[tauri::command]
fn window_maximize(app: AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        if w.is_maximized().unwrap_or(false) {
            let _ = w.unmaximize();
        } else {
            let _ = w.maximize();
        }
    }
}

#[tauri::command]
fn window_close_to_tray(app: AppHandle) {
    // Destroy WebView2 completely when closing to tray so ZERO WebView2 RAM remains in background!
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.destroy();
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportCsvResult {
    ok: bool,
    path: Option<String>,
}

#[tauri::command]
async fn export_history_csv(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
) -> Result<ExportCsvResult, String> {
    let default_name = format!("WattPulse-History-{}.csv", Local::now().format("%Y-%m-%d"));
    let (tx, rx) = std::sync::mpsc::channel();
    app.dialog()
        .file()
        .set_file_name(&default_name)
        .add_filter("CSV", &["csv"])
        .save_file(move |p| {
            let _ = tx.send(p);
        });

    let picked = rx.recv().ok().flatten();
    let Some(file_path) = picked else {
        return Ok(ExportCsvResult { ok: false, path: None });
    };
    let path_buf = file_path.into_path().map_err(|e| e.to_string())?;
    let core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
    core.store.export_csv_to_path(&path_buf)?;
    Ok(ExportCsvResult {
        ok: true,
        path: Some(path_buf.to_string_lossy().into_owned()),
    })
}

#[tauri::command]
fn reset_history(app: AppHandle, state: tauri::State<'_, SharedState>) -> Result<bool, String> {
    let hist = {
        let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
        core.store.reset_history();
        core.store.build_incremental_history_payload()
    };
    let _ = app.emit("wattpulse:history", &hist);
    Ok(true)
}

// ============================================================================
// Enterprise Mode Commands (Personal / Employee Lock / Admin Portal Gate)
// ============================================================================

#[tauri::command]
fn set_app_mode_personal(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
) -> Result<EnterpriseActionResult, String> {
    let saved = {
        let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
        if core.store.settings().enterprise.app_mode == "enterprise_employee"
            && core.store.settings().enterprise.policy.require_admin_to_unenroll
        {
            return Ok(EnterpriseActionResult {
                ok: false,
                settings: Some(redact_settings_from_store(&core.store)),
                error: Some(
                    "Máy đang thuộc quản lý Doanh nghiệp. Cần xác thực Quản trị viên hoặc Mã gỡ (Unenroll OTP) để đổi chế độ."
                        .into(),
                ),
                requires_totp: None,
            });
        }
        core.store.settings_mut().enterprise.app_mode = "personal".into();
        let gen = core.store.bump_enterprise_generation();
        core.store.save_settings_checked()?;
        state.ent_gate.set_state(false, gen);
        redact_settings_from_store(&core.store)
    };
    emit_settings(&app, &saved);
    Ok(EnterpriseActionResult {
        ok: true,
        settings: Some(saved),
        error: None,
        requires_totp: None,
    })
}

#[tauri::command]
fn open_mode_selector(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
) -> Result<EnterpriseActionResult, String> {
    let saved = {
        let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
        if core.store.settings().enterprise.app_mode == "enterprise_employee"
            && core.store.settings().enterprise.policy.require_admin_to_unenroll
        {
            return Ok(EnterpriseActionResult {
                ok: false,
                settings: Some(redact_settings_from_store(&core.store)),
                error: Some(
                    "Chế độ Nhân viên đang được khóa bởi chính sách công ty. Hãy dùng mục Rời khỏi Doanh nghiệp với mã xác thực của Admin."
                        .into(),
                ),
                requires_totp: None,
            });
        }
        core.store.settings_mut().enterprise.app_mode = "unset".into();
        let gen = core.store.bump_enterprise_generation();
        core.store.save_settings_checked()?;
        state.ent_gate.set_state(false, gen);
        redact_settings_from_store(&core.store)
    };
    emit_settings(&app, &saved);
    Ok(EnterpriseActionResult {
        ok: true,
        settings: Some(saved),
        error: None,
        requires_totp: None,
    })
}

#[tauri::command]
fn set_app_mode_admin_portal(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
    server_url: Option<String>,
) -> Result<EnterpriseActionResult, String> {
    let saved = {
        let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
        if core.store.settings().enterprise.app_mode == "enterprise_employee"
            && core.store.settings().enterprise.policy.require_admin_to_unenroll
        {
            return Ok(EnterpriseActionResult {
                ok: false,
                settings: Some(redact_settings_from_store(&core.store)),
                error: Some(
                    "Máy nhân viên đang bị khóa không thể chuyển sang cổng Quản trị."
                        .into(),
                ),
                requires_totp: None,
            });
        }
        if let Some(url) = server_url {
            if let Ok(clean) = normalize_server_url(&url) {
                core.store.settings_mut().enterprise.server_url = clean;
            }
        }
        core.store.settings_mut().enterprise.app_mode = "enterprise_admin".into();
        let gen = core.store.bump_enterprise_generation();
        core.store.save_settings_checked()?;
        state.ent_gate.set_state(false, gen);
        redact_settings_from_store(&core.store)
    };
    emit_settings(&app, &saved);
    Ok(EnterpriseActionResult {
        ok: true,
        settings: Some(saved),
        error: None,
        requires_totp: None,
    })
}

#[tauri::command]
async fn enterprise_enroll(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
    req: EnrollRequest,
) -> Result<EnterpriseActionResult, String> {
    let core_arc = state.core.clone();
    let ent_gate = state.ent_gate.clone();
    let app_clone = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (snap_opt, start_gen) = core_arc
            .lock()
            .ok()
            .map(|c| (c.latest_snapshot.clone(), c.store.enterprise_generation()))
            .unwrap_or((None, 0));

        match ent_gate.admit_pre_enroll(start_gen, || enroll_with_server(&req, snap_opt.as_ref())) {
            Ok((base_url, resp)) => {
                let now_ms = Local::now().timestamp_millis();
                let (hb_payload_opt, enroll_gen) = {
                    let mut core = match core_arc.lock() {
                        Ok(g) => g,
                        Err(_) => {
                            return EnterpriseActionResult {
                                ok: false,
                                settings: None,
                                error: Some("Lock error".into()),
                                requires_totp: None,
                            }
                        }
                    };
                    if core.store.enterprise_generation() != start_gen {
                        return EnterpriseActionResult {
                            ok: false,
                            settings: Some(redact_settings_from_store(&core.store)),
                            error: Some("Yêu cầu kích hoạt đã bị hủy do thay đổi chế độ cục bộ.".into()),
                            requires_totp: None,
                        };
                    }
                    let display_name = if req.display_name.trim().is_empty() {
                        enterprise::detect_hostname()
                    } else {
                        req.display_name.trim().to_string()
                    };
                    if let Err(err) = core.store.commit_enterprise_enrollment_checked(
                        &resp.device_token,
                        |s| {
                            s.enterprise.app_mode = "enterprise_employee".into();
                            s.enterprise.server_url = base_url.clone();
                            s.enterprise.org_id = resp.org_id.clone();
                            s.enterprise.org_name = resp.org_name.clone();
                            s.enterprise.department = resp.department.clone();
                            s.enterprise.device_id = resp.device_id.clone();
                            s.enterprise.device_name = display_name.clone();
                            s.enterprise.enrolled_at = Some(now_ms);
                            s.enterprise.last_sync_ts = Some(now_ms);
                            s.enterprise.last_sync_error = None;
                            apply_policy_to_settings(s, &resp.policy);
                        },
                    ) {
                        return EnterpriseActionResult {
                            ok: false,
                            settings: None,
                            error: Some(err),
                            requires_totp: None,
                        };
                    }
                    let new_gen = core.store.enterprise_generation();
                    ent_gate.set_state(true, new_gen);
                    let s_clone = redact_settings_from_store(&core.store);
                    let hb = core
                        .latest_snapshot
                        .as_ref()
                        .map(|snap| build_heartbeat_payload(snap, core.store.settings()));
                    emit_settings(&app_clone, &s_clone);
                    (hb, new_gen)
                };

                if let Some(hb) = hb_payload_opt {
                    let _ = ent_gate.admit_and_send(enroll_gen, || {
                        send_heartbeat(&base_url, &resp.device_token, &hb)
                    });
                }

                match core_arc.lock() {
                    Ok(core) => finalize_post_enroll_result(&core.store, enroll_gen),
                    Err(_) => EnterpriseActionResult {
                        ok: false,
                        settings: None,
                        error: Some("Lock error".into()),
                        requires_totp: None,
                    },
                }
            }
            Err(err) => EnterpriseActionResult {
                ok: false,
                settings: None,
                error: Some(err),
                requires_totp: None,
            },
        }
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn enterprise_unenroll(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
    req: UnenrollRequest,
) -> Result<EnterpriseActionResult, String> {
    let core_arc = state.core.clone();
    let ent_gate = state.ent_gate.clone();
    let app_clone = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (server_url, token_opt, start_gen) = {
            let core = match core_arc.lock() {
                Ok(g) => g,
                Err(_) => {
                    return EnterpriseActionResult {
                        ok: false,
                        settings: None,
                        error: Some("Lock error".into()),
                        requires_totp: None,
                    }
                }
            };
            (
                core.store.settings().enterprise.server_url.clone(),
                core.store.enterprise_device_token(),
                core.store.enterprise_generation(),
            )
        };

        let Some(device_token) = token_opt else {
            return EnterpriseActionResult {
                ok: false,
                settings: None,
                error: Some("Không tìm thấy token thiết bị đang hoạt động.".into()),
                requires_totp: None,
            };
        };

        let unenroll_res = ent_gate.admit_and_send(start_gen, || {
            unenroll_with_server(&server_url, &device_token, &req).map_err(|(m, totp)| {
                if totp {
                    format!("TOTP:{m}")
                } else {
                    m
                }
            })
        });

        match unenroll_res {
            Ok(()) => {
                let saved = {
                    let mut core = match core_arc.lock() {
                        Ok(g) => g,
                        Err(_) => {
                            return EnterpriseActionResult {
                                ok: false,
                                settings: None,
                                error: Some("Lock error".into()),
                                requires_totp: None,
                            }
                        }
                    };
                    if core.store.enterprise_generation() != start_gen {
                        return EnterpriseActionResult {
                            ok: core.store.settings().enterprise.app_mode != "enterprise_employee",
                            settings: Some(redact_settings_from_store(&core.store)),
                            error: None,
                            requires_totp: None,
                        };
                    }
                    match core.store.enterprise_local_opt_out_checked() {
                        Ok(_) => {
                            ent_gate.set_state(false, core.store.enterprise_generation());
                            let snap = redact_settings_from_store(&core.store);
                            emit_settings(&app_clone, &snap);
                            snap
                        }
                        Err(err) => {
                            return EnterpriseActionResult {
                                ok: false,
                                settings: None,
                                error: Some(err),
                                requires_totp: None,
                            }
                        }
                    }
                };
                EnterpriseActionResult {
                    ok: true,
                    settings: Some(saved),
                    error: None,
                    requires_totp: None,
                }
            }
            Err(raw_msg) => {
                let (req_totp, msg) = if let Some(rest) = raw_msg.strip_prefix("TOTP:") {
                    (true, rest.to_string())
                } else {
                    (false, raw_msg)
                };
                let cur_snap = core_arc.lock().ok().and_then(|core| {
                    if core.store.enterprise_generation() != start_gen {
                        Some(redact_settings_from_store(&core.store))
                    } else {
                        None
                    }
                });
                EnterpriseActionResult {
                    ok: false,
                    settings: cur_snap,
                    error: Some(msg),
                    requires_totp: if req_totp { Some(true) } else { None },
                }
            }
        }
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn enterprise_local_opt_out(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
) -> Result<EnterpriseActionResult, String> {
    let saved = {
        let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
        if let Err(err) = core.store.enterprise_local_opt_out_checked() {
            return Ok(EnterpriseActionResult {
                ok: false,
                settings: Some(redact_settings_from_store(&core.store)),
                error: Some(err),
                requires_totp: None,
            });
        }
        state
            .ent_gate
            .set_state(false, core.store.enterprise_generation());
        let snap = redact_settings_from_store(&core.store);
        emit_settings(&app, &snap);
        snap
    };
    Ok(EnterpriseActionResult {
        ok: true,
        settings: Some(saved),
        error: None,
        requires_totp: None,
    })
}

#[tauri::command]
async fn enterprise_sync_now(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
) -> Result<EnterpriseActionResult, String> {
    let core_arc = state.core.clone();
    let ent_gate = state.ent_gate.clone();
    let app_clone = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let work = core_arc.lock().ok().and_then(|core| {
            if core.store.settings().enterprise.app_mode != "enterprise_employee" {
                return None;
            }
            let token = core.store.enterprise_device_token()?;
            let snap = core.latest_snapshot.clone()?;
            let url = core.store.settings().enterprise.server_url.clone();
            let payload = build_heartbeat_payload(&snap, core.store.settings());
            let gen = core.store.enterprise_generation();
            Some((url, token, payload, gen))
        });

        let Some((url, token, payload, start_gen)) = work else {
            return EnterpriseActionResult {
                ok: false,
                settings: None,
                error: Some("Máy chưa kích hoạt chế độ Nhân viên hoặc chưa có dữ liệu đo.".into()),
                requires_totp: None,
            };
        };

        let now_ms = Local::now().timestamp_millis();
        match ent_gate.admit_and_send(start_gen, || send_heartbeat(&url, &token, &payload)) {
            Ok(resp) => {
                let saved = {
                    let mut core = core_arc.lock().unwrap();
                    if core.store.enterprise_generation() != start_gen
                        || core.store.settings().enterprise.app_mode != "enterprise_employee"
                    {
                        return EnterpriseActionResult {
                            ok: false,
                            settings: Some(redact_settings_from_store(&core.store)),
                            error: Some("Đồng bộ đã bị hủy do người dùng đã ngừng kết nối Enterprise.".into()),
                            requires_totp: None,
                        };
                    }
                    let s = core.store.settings_mut();
                    s.enterprise.last_sync_ts = Some(now_ms);
                    s.enterprise.last_sync_error = None;
                    if let Some(pol) = resp.policy {
                        apply_policy_to_settings(s, &pol);
                    }
                    core.store.save_settings();
                    let snap = redact_settings_from_store(&core.store);
                    emit_settings(&app_clone, &snap);
                    snap
                };
                EnterpriseActionResult {
                    ok: true,
                    settings: Some(saved),
                    error: None,
                    requires_totp: None,
                }
            }
            Err(err) => {
                let saved = {
                    let mut core = core_arc.lock().unwrap();
                    if core.store.enterprise_generation() != start_gen
                        || core.store.settings().enterprise.app_mode != "enterprise_employee"
                    {
                        return EnterpriseActionResult {
                            ok: false,
                            settings: Some(redact_settings_from_store(&core.store)),
                            error: Some(err),
                            requires_totp: None,
                        };
                    }
                    core.store.settings_mut().enterprise.last_sync_error = Some(err.clone());
                    core.store.save_settings();
                    let snap = redact_settings_from_store(&core.store);
                    emit_settings(&app_clone, &snap);
                    snap
                };
                EnterpriseActionResult {
                    ok: false,
                    settings: Some(saved),
                    error: Some(err),
                    requires_totp: None,
                }
            }
        }
    })
    .await
    .map_err(|e| e.to_string())
}

// ============================================================================
// Main Entry Point
// ============================================================================

fn main() {
    // Ensure WebView2 inherits lean browser flags even before first window creation (Windows only)
    #[cfg(target_os = "windows")]
    std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", LEAN_WEBVIEW2_ARGS);
    sensors::apply_self_eco_qos();
    register_protocol_and_aumid();

    let args: Vec<String> = std::env::args().collect();
    let is_autostart = args.iter().any(|a| a.eq_ignore_ascii_case("--autostart"));

    let data_dir = wattpulse_data_dir();
    let mut store =
        EnergyStore::open(&data_dir).expect("Failed to open WattPulse SQLite database");
    let startup_now_ms = Local::now().timestamp_millis();
    if store
        .settings()
        .power_automation
        .idle_policy
        .one_shot_until_ms
        .is_some_and(|u| u <= startup_now_ms)
    {
        let pol = &mut store.settings_mut().power_automation.idle_policy;
        pol.one_shot_until_ms = None;
        pol.one_shot_label = None;
        store.save_settings();
    }
    let init_settings = store.settings().clone();
    sync_startup(init_settings.launch_at_startup);

    let controller = WindowsSystemController::default();
    #[cfg(windows)]
    let notices = controller.notices.clone();
    let automation = PowerAutomationEngine::new(Box::new(controller));
    let core = Arc::new(Mutex::new(AppCore {
        store,
        automation,
        hud_scene: HudSceneTracker::new(),
        last_gpu_encode_pct: 0.0,
        latest_raw_tick: None,
        latest_snapshot: None,
        latest_smart_plug: None,
    }));

    let quitting = Arc::new(AtomicBool::new(false));
    let dashboard_open = Arc::new(AtomicBool::new(false));

    let core_for_setup = core.clone();
    let quitting_for_setup = quitting.clone();
    let dash_for_setup = dashboard_open.clone();
    let init_args = args.clone();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            let has_proto = argv.iter().any(|a| a.to_lowercase().contains("wattpulse://"));
            if has_proto {
                handle_protocol_args(app, &argv);
            } else {
                open_or_focus_dashboard(app);
            }
        }))
        .setup(move |app| {
            let app_handle = app.handle().clone();

            // 1. Spawn Native Win32/GDI+ Floating HUD (Zero WebView2!)
            let init_hud_data = {
                let g = core_for_setup.lock().unwrap();
                g.build_hud()
            };
            let core_hud_cb = core_for_setup.clone();
            let app_hud_cb = app_handle.clone();
            let hud_handle = Arc::new(NativeHudHandle::spawn(init_hud_data,
                #[cfg(windows)]
                notices,
                move |ev| {
                match ev {
                    HudEvent::OpenDashboard => open_or_focus_dashboard(&app_hud_cb),
                    #[cfg(windows)]
                    HudEvent::DismissAlert(id) => {
                        if let Some(state) = app_hud_cb.try_state::<SharedState>() {
                            let _ = dismiss_alert(app_hud_cb.clone(), state, id);
                        }
                    }
                    HudEvent::PositionSaved(x, y) => {
                        if let Ok(mut c) = core_hud_cb.lock() {
                            c.store.settings_mut().hud_position = Some(HudPosition { x, y });
                            c.store.save_settings();
                            let s = c.store.settings().clone();
                            emit_settings(&app_hud_cb, &s);
                        }
                    }
                    HudEvent::WidthChanged(w) => {
                        if let Ok(mut c) = core_hud_cb.lock() {
                            c.store.settings_mut().hud_width = w;
                            c.store.save_settings();
                            let s = c.store.settings().clone();
                            emit_settings(&app_hud_cb, &s);
                        }
                    }
                    HudEvent::ToggleExpanded(exp) => {
                        if let Ok(mut c) = core_hud_cb.lock() {
                            c.store.settings_mut().hud_expanded = exp;
                            c.store.save_settings();
                            let s = c.store.settings().clone();
                            let hd = c.build_hud();
                            drop(c);
                            if let Some(st) = app_hud_cb.try_state::<SharedState>() {
                                st.hud.update(hd);
                            }
                            emit_settings(&app_hud_cb, &s);
                        }
                    }
                    HudEvent::ToggleVisibleHotkey => {
                        if let Ok(mut c) = core_hud_cb.lock() {
                            let next = !c.store.settings().hud_visible;
                            c.store.settings_mut().hud_visible = next;
                            c.store.save_settings();
                            let s = c.store.settings().clone();
                            let hd = c.build_hud();
                            drop(c);
                            if let Some(st) = app_hud_cb.try_state::<SharedState>() {
                                st.hud.update(hd);
                            }
                            emit_settings(&app_hud_cb, &s);
                        }
                    }
                }
            }));
            hud_handle.attach_app(app_handle.clone());

            let ent_gate = Arc::new(EnterpriseNetGate::new(
                init_settings.enterprise.app_mode == "enterprise_employee",
                0,
            ));

            app.manage(SharedState {
                core: core_for_setup.clone(),
                ent_gate: ent_gate.clone(),
                hud: hud_handle.clone(),
                quitting: quitting_for_setup.clone(),
                dashboard_open: dash_for_setup.clone(),
            });

            // 2. System Tray Icon & Context Menu
            let mi_open = MenuItem::with_id(app, "open", "Mở WattPulse Dashboard", true, None::<&str>)?;
            let mi_sep1 = PredefinedMenuItem::separator(app)?;
            let mi_m_free = MenuItem::with_id(app, "mode_freedom", "Chế độ: Tự do (Max Hz)", true, None::<&str>)?;
            let mi_m_bal = MenuItem::with_id(app, "mode_balanced", "Chế độ: Cân bằng (Auto-Boost)", true, None::<&str>)?;
            let mi_m_eco = MenuItem::with_id(app, "mode_eco", "Chế độ: Tiết kiệm", true, None::<&str>)?;
            let mi_m_ult = MenuItem::with_id(app, "mode_ultra", "Chế độ: Siêu tiết kiệm", true, None::<&str>)?;
            let mi_sep2 = PredefinedMenuItem::separator(app)?;
            let mi_hud = MenuItem::with_id(app, "toggle_hud", "Hiện / Ẩn HUD góc màn hình", true, None::<&str>)?;
            let mi_snap = MenuItem::with_id(app, "snap_hud", "Đưa HUD về góc phải trên", true, None::<&str>)?;
            let mi_sep_ka = PredefinedMenuItem::separator(app)?;
            let mi_ka_30 = MenuItem::with_id(app, "keep_awake_30m", "Giữ sáng nhanh: 30 phút", true, None::<&str>)?;
            let mi_ka_60 = MenuItem::with_id(app, "keep_awake_60m", "Giữ sáng nhanh: 1 giờ", true, None::<&str>)?;
            let mi_ka_off = MenuItem::with_id(app, "keep_awake_off", "Tắt giữ sáng nhanh", true, None::<&str>)?;
            let mi_sep3 = PredefinedMenuItem::separator(app)?;
            let mi_quit = MenuItem::with_id(app, "quit", "Thoát WattPulse", true, None::<&str>)?;

            let menu = Menu::with_items(
                app,
                &[
                    &mi_open, &mi_sep1, &mi_m_free, &mi_m_bal, &mi_m_eco, &mi_m_ult, &mi_sep2,
                    &mi_hud, &mi_snap, &mi_sep_ka, &mi_ka_30, &mi_ka_60, &mi_ka_off, &mi_sep3,
                    &mi_quit,
                ],
            )?;

            let mut tray_builder = TrayIconBuilder::new()
                .menu(&menu)
                .tooltip("WattPulse — Giám sát & Tiết kiệm điện PC")
                .on_menu_event(|app, ev| match ev.id().as_ref() {
                    "open" => open_or_focus_dashboard(app),
                    "mode_freedom" | "mode_balanced" | "mode_eco" | "mode_ultra" => {
                        let mode = ev.id().as_ref().trim_start_matches("mode_").to_string();
                        if let Some(st) = app.try_state::<SharedState>() {
                            let (saved, hd, snap_emit) = {
                                let mut c = st.core.lock().unwrap();
                                c.apply_user_power_mode(&mode)
                            };
                            st.hud.update(hd);
                            emit_settings(&app, &saved);
                            if let Some(s) = snap_emit {
                                let _ = app.emit("wattpulse:tick", &s);
                            }
                        }
                    }
                    "toggle_hud" => {
                        if let Some(st) = app.try_state::<SharedState>() {
                            let (saved, hd) = {
                                let mut c = st.core.lock().unwrap();
                                let next = !c.store.settings().hud_visible;
                                c.store.settings_mut().hud_visible = next;
                                c.store.save_settings();
                                let sc = c.store.settings().clone();
                                let hd = c.build_hud();
                                (sc, hd)
                            };
                            st.hud.update(hd);
                            emit_settings(&app, &saved);
                        }
                    }
                    "snap_hud" => {
                        if let Some(st) = app.try_state::<SharedState>() {
                            let (saved, hd) = {
                                let mut c = st.core.lock().unwrap();
                                c.store.settings_mut().hud_position = None;
                                c.store.save_settings();
                                let sc = c.store.settings().clone();
                                let hd = c.build_hud();
                                (sc, hd)
                            };
                            st.hud.update(hd);
                            st.hud.snap_top_right();
                            emit_settings(&app, &saved);
                        }
                    }
                    "keep_awake_30m" | "keep_awake_60m" | "keep_awake_off" => {
                        if let Some(st) = app.try_state::<SharedState>() {
                            let now_ms = Local::now().timestamp_millis();
                            let (dur, lbl) = match ev.id().as_ref() {
                                "keep_awake_30m" => (Some(30), Some("Giữ sáng 30 phút".to_string())),
                                "keep_awake_60m" => (Some(60), Some("Giữ sáng 1 giờ".to_string())),
                                _ => (Some(0), None),
                            };
                            if let Ok(mut core) = st.core.lock() {
                                core.update_keep_awake_oneshot(app, now_ms, dur, None, lbl);
                            }
                        }
                    }
                    "quit" => {
                        if let Some(st) = app.try_state::<SharedState>() {
                            st.quitting.store(true, Ordering::SeqCst);
                            if let Ok(mut c) = st.core.lock() {
                                c.automation.release_keep_awake_on_exit();
                                c.automation.restore_all_mitigated_apps();
                                c.store.flush();
                            }
                            st.hud.shutdown();
                        }
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, ev| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = ev
                    {
                        open_or_focus_dashboard(tray.app_handle());
                    }
                });

            if let Some(icon) = app.default_window_icon().cloned() {
                tray_builder = tray_builder.icon(icon);
            }
            let _tray = tray_builder.build(app)?;

            // 3. Dedicated Smart Plug LAN Polling Thread (Never blocks telemetry!)
            {
                let core_sp = core_for_setup.clone();
                let quit_sp = quitting_for_setup.clone();
                thread::spawn(move || {
                    while !quit_sp.load(Ordering::Relaxed) {
                        let (cfg, secret_err) = core_sp
                            .lock()
                            .ok()
                            .map(|c| {
                                (
                                    c.store.settings().smart_plug.clone(),
                                    c.store.smart_plug_secret_error().map(str::to_string),
                                )
                            })
                            .unwrap_or_default();
                        if cfg.enabled && !cfg.host.trim().is_empty() {
                            let res = if let Some(err) = secret_err {
                                SmartPlugTestResult {
                                    ok: false,
                                    watts: None,
                                    voltage_v: None,
                                    current_a: None,
                                    energy_kwh: None,
                                    energy_counter_kind: None,
                                    month_energy_kwh: None,
                                    provider_label: None,
                                    error: Some(format!("Kho bí mật ổ cắm bị lỗi ({err}); tạm dừng đọc.")),
                                }
                            } else {
                                poll_smart_plug(&cfg)
                            };
                            let live = to_live_status(&cfg, &res, Local::now().timestamp_millis());
                            if let Ok(mut c) = core_sp.lock() {
                                c.latest_smart_plug = Some(live);
                            }
                            thread::sleep(Duration::from_secs(cfg.poll_interval_sec.clamp(1, 30) as u64));
                        } else {
                            if let Ok(mut c) = core_sp.lock() {
                                c.latest_smart_plug = None;
                            }
                            thread::sleep(Duration::from_secs(3));
                        }
                    }
                });
            }

            // 3b. Dedicated Enterprise Employee Telemetry Heartbeat Thread (Zero UI blocking!)
            {
                let core_ent = core_for_setup.clone();
                let ent_gate_hb = ent_gate.clone();
                let quit_ent = quitting_for_setup.clone();
                let app_ent = app_handle.clone();
                thread::spawn(move || {
                    while !quit_ent.load(Ordering::Relaxed) {
                        let work = core_ent.lock().ok().and_then(|c| {
                            let ent = &c.store.settings().enterprise;
                            if ent.app_mode != "enterprise_employee" || ent.server_url.is_empty() {
                                return None;
                            }
                            let token = c.store.enterprise_device_token()?;
                            let snap = c.latest_snapshot.as_ref()?;
                            let payload = build_heartbeat_payload(snap, c.store.settings());
                            let interval = ent.policy.telemetry_interval_sec.clamp(15, 600) as u64;
                            let gen = c.store.enterprise_generation();
                            Some((ent.server_url.clone(), token, payload, interval, gen))
                        });

                        if let Some((url, token, payload, interval_sec, start_gen)) = work {
                            let now_ms = Local::now().timestamp_millis();
                            match ent_gate_hb
                                .admit_and_send(start_gen, || send_heartbeat(&url, &token, &payload))
                            {
                                Ok(resp) => {
                                    if let Ok(mut c) = core_ent.lock() {
                                        if c.store.enterprise_generation() == start_gen
                                            && c.store.settings().enterprise.app_mode
                                                == "enterprise_employee"
                                        {
                                            let s = c.store.settings_mut();
                                            s.enterprise.last_sync_ts = Some(now_ms);
                                            s.enterprise.last_sync_error = None;
                                            if let Some(pol) = resp.policy {
                                                apply_policy_to_settings(s, &pol);
                                            }
                                            c.store.save_settings();
                                            let sc = redact_settings_from_store(&c.store);
                                            emit_settings(&app_ent, &sc);
                                        }
                                    }
                                }
                                Err(err) => {
                                    if let Ok(mut c) = core_ent.lock() {
                                        if c.store.enterprise_generation() == start_gen
                                            && c.store.settings().enterprise.app_mode
                                                == "enterprise_employee"
                                        {
                                            c.store.settings_mut().enterprise.last_sync_error =
                                                Some(err);
                                            c.store.save_settings();
                                            let sc = redact_settings_from_store(&c.store);
                                            emit_settings(&app_ent, &sc);
                                        }
                                    }
                                }
                            }
                            for _ in 0..interval_sec {
                                if quit_ent.load(Ordering::Relaxed) {
                                    break;
                                }
                                thread::sleep(Duration::from_secs(1));
                            }
                        } else {
                            thread::sleep(Duration::from_secs(4));
                        }
                    }
                });
            }

            // 4. Main Pure-Rust Win32 Telemetry + Automation Loop
            {
                let core_t = core_for_setup.clone();
                let hud_t = hud_handle.clone();
                let quit_t = quitting_for_setup.clone();
                let dash_t = dash_for_setup.clone();
                let app_t = app_handle.clone();
                thread::spawn(move || {
                    let mut collector = TelemetryCollector::new();
                    let mut last_history_emit = Instant::now();
                    let mut initial_backfill_done = false;
                    let mut prev_loop_wall_ms: i64 = Local::now().timestamp_millis();

                    // Brief prime delay for PDH deltas
                    thread::sleep(Duration::from_millis(350));

                    while !quit_t.load(Ordering::Relaxed) {
                        #[cfg(windows)]
                        let unsaved_keys = match core_t.lock() {
                            Ok(core) => core.store.settings().power_automation.idle_policy.unsaved_work_app_keys.clone(),
                            Err(_) => break,
                        };
                        #[cfg(windows)]
                        let raw = collector.collect_tick(&unsaved_keys);
                        #[cfg(not(windows))]
                        let raw = collector.collect_tick();
                        let loop_wall_ms = if raw.ts > 0 {
                            raw.ts
                        } else {
                            Local::now().timestamp_millis()
                        };
                        let wake_gap_ms = loop_wall_ms - prev_loop_wall_ms;
                        prev_loop_wall_ms = loop_wall_ms;
                        // Normal loop period is ~1.5s; a wall-clock jump > 25s indicates OS suspend/resume
                        let detected_wake_resume = initial_backfill_done && wake_gap_ms > 25_000;

                        let (
                            hud_data,
                            backfill_wall_cat,
                            wake_sync_ctx,
                        ) = {
                            let mut core = match core_t.lock() {
                                Ok(g) => g,
                                Err(_) => break,
                            };
                            #[cfg(windows)]
                            if core.store.settings().power_automation.idle_policy.unsaved_work_app_keys != unsaved_keys {
                                // Sample again before evaluating power rules against newly protected apps.
                                continue;
                            }

                            let AppCore {
                                ref mut store,
                                ref mut automation,
                                ref mut hud_scene,
                                ref mut last_gpu_encode_pct,
                                ref mut latest_raw_tick,
                                ref mut latest_snapshot,
                                ref latest_smart_plug,
                            } = *core;

                            // Capture pre-tick anchors before `record_tick_with_options` updates them!
                            let pre_wake_plug_anchor = if detected_wake_resume {
                                store.last_plug_anchor()
                            } else {
                                None
                            };
                            let (_pre_is_laptop, pre_wake_ac, pre_wake_batt_wh) =
                                store.last_power_context();

                            *last_gpu_encode_pct = raw.gpu_video_encode_pct;
                            *latest_raw_tick = Some(raw.clone());

                            let sp_fresh = latest_smart_plug.clone().filter(|sp| {
                                sp.enabled
                                    && sp.connected
                                    && sp
                                        .last_updated_ts
                                        .map(|ts| Local::now().timestamp_millis() - ts < 15_000)
                                        .unwrap_or(false)
                            });

                            let mon_off_for_idle = raw.display_off_confirmed
                                && automation.is_monitor_off_for_idle(raw.idle_sec);
                            let mut snap =
                                store.record_tick_with_options(&raw, sp_fresh, mon_off_for_idle);
                            let auto_out = {
                                let (settings_ref, icons_ref, bp_mut) = store.automation_inputs_mut();
                                automation.process_tick(&raw, &snap, settings_ref, icons_ref, bp_mut)
                            };

                            let savings_summary = store.record_savings_tick(
                                &auto_out.savings_eval,
                                auto_out.dt_sec,
                                raw.ts,
                                auto_out.calibrating,
                                auto_out.calibration_step_label,
                            );

                            let mut settings_emit = None;
                            if let Some(new_mode) = auto_out.auto_switched_mode {
                                store.settings_mut().power_automation.active_mode = new_mode;
                                store.save_settings();
                                settings_emit = Some(store.settings().clone());
                            }

                            let mut auto_state = auto_out.automation;
                            auto_state.estimated_saved_wh_today =
                                (savings_summary.today_saved_kwh * 1000.0 * 10.0).round() / 10.0;
                            auto_state.estimated_saved_vnd_today =
                                savings_summary.today_saved_vnd.round();
                            snap.automation = Some(auto_state);
                            snap.budget = Some(auto_out.budget);
                            snap.savings = Some(savings_summary);

                            let scene_res = hud_scene.observe_tick(
                                &raw,
                                &snap,
                                store.settings(),
                                auto_out.boost_transition.as_ref(),
                            );
                            if let Some(ref mut auto_state) = snap.automation {
                                auto_state.hud_scene = Some(scene_res.scene.as_str().to_string());
                                auto_state.hud_scene_app_name =
                                    Some(scene_res.scene_app_name.clone());
                                auto_state.hud_preview_id = hud_scene.preview_id().map(str::to_owned);
                            }

                            let hd = build_hud_render_data(
                                store.settings(),
                                Some(&snap),
                                hud_scene,
                                *last_gpu_encode_pct,
                            );
                            let backfill_meta = if !initial_backfill_done {
                                let seed_wall_w = store
                                    .historical_live_avg_watts()
                                    .unwrap_or_else(|| snap.wall_watts.clamp(45.0, 220.0));
                                let (_, cur_ac, _) = store.last_power_context();
                                Some((seed_wall_w, snap.category_watts.clone(), cur_ac))
                            } else {
                                None
                            };

                            let wake_ctx = if detected_wake_resume {
                                let seed_wall_w = store
                                    .historical_live_avg_watts()
                                    .unwrap_or_else(|| snap.wall_watts.clamp(45.0, 220.0));
                                let (_, post_ac, post_batt_wh) = store.last_power_context();
                                Some((
                                    seed_wall_w,
                                    snap.category_watts.clone(),
                                    pre_wake_plug_anchor,
                                    pre_wake_ac,
                                    post_ac,
                                    pre_wake_batt_wh,
                                    post_batt_wh,
                                ))
                            } else {
                                None
                            };

                            let is_dash_open = dash_t.load(Ordering::Relaxed);
                            let needs_webview_tick = is_dash_open
                                || (!cfg!(target_os = "windows") && store.settings().hud_visible);
                            let (emit_snap, hist_emit) = if needs_webview_tick {
                                let mut s_ipc = snap.clone();
                                store.strip_sent_icons_from_snapshot(&mut s_ipc);
                                let h = if is_dash_open
                                    && last_history_emit.elapsed().as_secs()
                                        >= HISTORY_EMIT_INTERVAL_SECS
                                {
                                    last_history_emit = Instant::now();
                                    Some(store.build_incremental_history_payload())
                                } else {
                                    None
                                };
                                (Some(s_ipc), h)
                            } else {
                                // Keep timer fresh while Dashboard is closed so reopening doesn't
                                // emit a duplicate history payload immediately after get_initial_state.
                                last_history_emit = Instant::now();
                                (None, None)
                            };

                            *latest_snapshot = Some(snap);

                            // Keep tick delivery ordered against IPC and tray updates using the same lock.
                            if let Some(snapshot) = emit_snap {
                                let _ = app_t.emit("wattpulse:tick", &snapshot);
                                if let Some(history) = hist_emit {
                                    let _ = app_t.emit("wattpulse:history", &history);
                                }
                                if let Some(settings) = settings_emit {
                                    emit_settings(&app_t, &settings);
                                }
                            }
                            (hd, backfill_meta, wake_ctx)
                        };

                        // Always update Native Win32 HUD (takes ~0.2ms, zero WebView2!)
                        hud_t.update(hud_data);


                        // Background 30-day Windows Event Log + MuiCache icon sync once after startup
                        if let Some((wall_w, cat_w, default_ac)) = backfill_wall_cat {
                            initial_backfill_done = true;
                            let core_bf = core_t.clone();
                            let app_bf = app_t.clone();
                            let dash_bf = dash_t.clone();
                            thread::spawn(move || {
                                let mut payload =
                                    srum::collect_windows_eventlog_backfill(30, default_ac);
                                payload.app_icons = sensors::harvest_muicache_icons();
                                if let Ok(mut c) = core_bf.lock() {
                                    c.store.apply_windows_backfill(&payload, wall_w, &cat_w);
                                    if dash_bf.load(Ordering::Relaxed) {
                                        let h = c.store.build_incremental_history_payload();
                                        let _ = app_bf.emit("wattpulse:history", &h);
                                    }
                                }
                            });
                        }

                        // Fast incremental 48h Event Log + Smart Plug + Laptop Recharge sync on OS wake resume
                        if let Some((
                            wall_w,
                            cat_w,
                            pre_plug_anchor,
                            pre_ac,
                            post_ac,
                            pre_batt_wh,
                            post_batt_wh,
                        )) = wake_sync_ctx
                        {
                            let core_wk = core_t.clone();
                            let app_wk = app_t.clone();
                            let dash_wk = dash_t.clone();
                            thread::spawn(move || {
                                // Brief settle so Windows flushes EventID 1/507 and Smart Plug thread polls post-wake counter
                                thread::sleep(Duration::from_millis(3000));
                                let payload = srum::collect_windows_eventlog_backfill(2, post_ac);
                                if let Ok(mut c) = core_wk.lock() {
                                    let post_plug = c.latest_smart_plug.clone();
                                    let settings_changed = c.store.reconcile_wake_gap(
                                        &payload,
                                        wall_w,
                                        &cat_w,
                                        pre_plug_anchor,
                                        post_plug.as_ref(),
                                        pre_ac,
                                        post_ac,
                                        pre_batt_wh,
                                        post_batt_wh,
                                    );
                                    if dash_wk.load(Ordering::Relaxed) {
                                        let h = c.store.build_incremental_history_payload();
                                        let _ = app_wk.emit("wattpulse:history", &h);
                                        if settings_changed {
                                            let sc = c.store.settings().clone();
                                            emit_settings(&app_wk, &sc);
                                        }
                                    }
                                }
                            });
                        }

                        let sleep_ms = 1500;
                        thread::sleep(Duration::from_millis(sleep_ms));
                    }
                });
            }

            // 5. Handle CLI protocol args or open Dashboard if user launched manually (not --autostart)
            let has_proto = init_args.iter().any(|a| a.to_lowercase().contains("wattpulse://"));
            if has_proto {
                handle_protocol_args(&app_handle, &init_args);
            } else if !is_autostart {
                open_or_focus_dashboard(&app_handle);
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_initial_state,
            update_settings,
            apply_power_mode,
            mitigate_app,
            toggle_protect_app,
            toggle_boost_app,
            test_smart_plug,
            trigger_monitor_off,
            set_keep_awake_oneshot,
            cancel_power_countdown,
            snooze_power_countdown,
            run_idle_rule_diagnostic,
            run_baseline_calibration,
            send_test_notification,
            dismiss_alert,
            restore_dismissed_alerts,
            sync_task_manager_quick,
            sync_task_manager_srum,
            open_dashboard,
            toggle_hud,
            snap_hud_top_right,
            hud_drag_start,
            hud_drag_end,
            set_hud_awake,
            set_hud_width,
            set_hud_click_through,
            set_hud_expanded,
            preview_hud_scene,
            window_minimize,
            window_maximize,
            window_close_to_tray,
            export_history_csv,
            reset_history,
            set_app_mode_personal,
            open_mode_selector,
            set_app_mode_admin_portal,
            enterprise_enroll,
            enterprise_unenroll,
            enterprise_local_opt_out,
            enterprise_sync_now,
        ])
        .build(tauri::generate_context!())
        .expect("Failed to build WattPulse Tauri application");

    app.run(|app_handle, event| {
        if let RunEvent::ExitRequested { api, .. } = event {
            let is_quitting = app_handle
                .try_state::<SharedState>()
                .map(|st| st.quitting.load(Ordering::SeqCst))
                .unwrap_or(false);
            if !is_quitting {
                // Keep Native HUD + Tray alive when WebView2 Dashboard is destroyed!
                api.prevent_exit();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{HISTORY_EMIT_INTERVAL_SECS, LEAN_WEBVIEW2_ARGS, LEGACY_ELECTRON_STARTUP_VALUES};

    #[test]
    fn webview2_args_do_not_cap_v8_heap_and_history_interval_is_throttled() {
        assert!(!LEAN_WEBVIEW2_ARGS.contains("max-old-space-size"));
        assert!(!LEAN_WEBVIEW2_ARGS.contains("--disable-software-rasterizer"));
        assert!(!LEAN_WEBVIEW2_ARGS.contains("CalculateNativeWinOcclusion"));
        assert!(LEAN_WEBVIEW2_ARGS.contains("--disable-gpu"));
        assert!((15..=30).contains(&HISTORY_EMIT_INTERVAL_SECS));
    }

    #[test]
    fn startup_sync_cleans_legacy_electron_autostart_values() {
        assert!(LEGACY_ELECTRON_STARTUP_VALUES.contains(&"electron.app.WattPulse"));
        assert!(LEGACY_ELECTRON_STARTUP_VALUES.contains(&"com.wattpulse.pcenergy"));
    }

    #[test]
    fn keep_awake_oneshot_mutation_sets_clamped_deadline_and_clears_on_zero_or_null() {
        let mut pol = crate::types::IdleAutomationPolicy::default();
        let now_ms = 1_700_000_000_000_i64;

        // Set 30 min with label
        super::apply_keep_awake_oneshot_mutation(
            &mut pol,
            now_ms,
            Some(30),
            None,
            Some("  Chép bài  ".into()),
        );
        assert_eq!(pol.one_shot_until_ms, Some(now_ms + 30 * 60_000));
        assert_eq!(pol.one_shot_label.as_deref(), Some("Chép bài"));

        // Clear via `{ durationMin: 0, untilMs: null, label: null }`
        super::apply_keep_awake_oneshot_mutation(&mut pol, now_ms, Some(0), None, None);
        assert_eq!(pol.one_shot_until_ms, None);
        assert_eq!(pol.one_shot_label, None);

        // Set explicit untilMs, then clear via `{ durationMin: null, untilMs: null, label: null }`
        super::apply_keep_awake_oneshot_mutation(
            &mut pol,
            now_ms,
            None,
            Some(now_ms + 45 * 60_000),
            Some("Học nhóm".into()),
        );
        assert_eq!(pol.one_shot_until_ms, Some(now_ms + 45 * 60_000));
        super::apply_keep_awake_oneshot_mutation(&mut pol, now_ms, None, None, None);
        assert_eq!(pol.one_shot_until_ms, None);
        assert_eq!(pol.one_shot_label, None);
    }

    #[test]
    fn dashboard_patch_preserves_the_server_owned_tray_oneshot() {
        let temp = std::env::temp_dir();
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let path = temp.join(format!("wattpulse-oneshot-{}-{unique}", std::process::id()));
        {
            let mut store = super::EnergyStore::open(&path).unwrap();
            let mut stale = serde_json::to_value(store.settings().power_automation.idle_policy.clone()).unwrap();
            let now = 1_700_000_000_000;
            super::apply_keep_awake_oneshot_mutation(
                &mut store.settings_mut().power_automation.idle_policy,
                now, Some(30), None, Some("Khay hệ thống".into()),
            );
            store.save_settings();

            stale["dryRun"] = serde_json::json!(true);
            let saved = super::merge_dashboard_settings(&mut store, serde_json::json!({
                "powerAutomation": { "idlePolicy": stale }
            }));
            let idle = saved.power_automation.idle_policy;
            assert_eq!(idle.one_shot_until_ms, Some(now + 30 * 60_000));
            assert_eq!(idle.one_shot_label.as_deref(), Some("Khay hệ thống"));
            assert!(idle.dry_run);

            let saved = super::merge_dashboard_settings(&mut store, serde_json::json!({
                "powerAutomation": { "idlePolicy": { "protectUnsavedWork": false } }
            }));
            assert!(saved.power_automation.idle_policy.dry_run);
            assert!(!saved.power_automation.idle_policy.protect_unsaved_work);
            assert_eq!(saved.power_automation.idle_policy.one_shot_until_ms, idle.one_shot_until_ms);
        }
        let resolved = path.canonicalize().unwrap();
        assert_eq!(resolved.parent(), Some(temp.canonicalize().unwrap().as_path()));
        std::fs::remove_dir_all(resolved).unwrap();
    }

    #[test]
    fn display_dimming_and_late_safety_commands_never_dispatch_system_power() {
        use super::idle_policy::{IdleAction, IdlePolicyEngine};
        use super::types::{AppLiveMetric, PowerAutomationSettings, RawSensorTick};

        let mut settings = PowerAutomationSettings::default();
        settings.idle_policy.use_custom_policy = true;
        let profile = &mut settings.idle_policy.profiles.default;
        profile.monitor_off_min = 1;
        profile.sleep_enabled = true;
        profile.sleep_after_min = 2;
        let t0 = 1_700_000_000_000_i64;

        for response in ["none", "workload", "cancel", "snooze", "one-shot", "unavailable"] {
            let mut engine = IdlePolicyEngine::new();
            let mut executed = Vec::new();
            let mut tick = |engine: &mut IdlePolicyEngine, offset: i64, console_state, workload| {
                let now = t0 + offset;
                let raw = RawSensorTick {
                    ts: now,
                    idle_sec: 75.0 + offset as f64 / 1000.0,
                    display_off_confirmed: super::media_activity::is_console_display_off(console_state),
                    sleep_to_shutdown_capability: (response == "unavailable")
                        .then(super::media_activity::unavailable_display_confirmation),
                    apps: if workload { vec![AppLiveMetric { app_key: "ffmpeg".into(), name: "FFmpeg".into(), ..Default::default() }] } else { Vec::new() },
                    ..Default::default()
                };
                let out = engine.tick(&raw, &settings, now);
                executed.extend(out.actions.into_iter().filter(|action| matches!(action,
                    IdleAction::TriggerMonitorOff | IdleAction::TriggerSleep | IdleAction::TriggerShutdownNonForced
                )));
                (raw, out.status)
            };
            tick(&mut engine, 0, 1, false);
            let (_, dim) = tick(&mut engine, 10_000, 2, false);
            assert_eq!(dim.stage, "monitor_off_pending_confirm");
            assert!(dim.seconds_until_next_action.is_none());
            let (_, off) = tick(&mut engine, 20_000, 0, false);
            if response == "unavailable" {
                assert_eq!(off.stage, "monitor_off_pending_confirm");
                assert!(off.system_blockers.iter().any(|blocker| blocker.kind == "capability"));
            } else {
                assert_eq!(off.seconds_until_next_action, Some(120));
            }
            for offset in [40_000, 60_000, 80_000, 100_000, 120_000] {
                tick(&mut engine, offset, 0, false);
            }
            let (raw, last) = tick(&mut engine, 139_000, 0, false);
            if response != "unavailable" {
                assert_eq!(last.pending_countdown.unwrap().remaining_sec, 1);
            }
            if response == "cancel" || response == "snooze" {
                let success = if response == "cancel" { engine.cancel_countdown() } else { engine.snooze_countdown(15) };
                assert!(success);
                let immediate = engine.diagnostic_snapshot(&raw, &settings, raw.ts);
                assert!(immediate.pending_countdown.is_none());
                assert_eq!(immediate.seconds_until_next_action, (response == "snooze").then_some(901));
            }
            if response == "one-shot" {
                let mut held = settings.clone();
                super::apply_keep_awake_oneshot_mutation(&mut held.idle_policy, raw.ts, Some(30), None, None);
                let immediate = engine.diagnostic_snapshot(&raw, &held, raw.ts);
                assert_eq!(immediate.stage, "keeping_awake");
                assert!(immediate.pending_countdown.is_none());
                let out = engine.tick(&raw, &held, t0 + 140_000);
                assert!(out.actions.is_empty());
            } else {
                tick(&mut engine, 140_000, 0, response == "workload");
            }
            let expected = if response == "none" { vec![IdleAction::TriggerMonitorOff, IdleAction::TriggerSleep] }
                else { vec![IdleAction::TriggerMonitorOff] };
            assert_eq!(executed, expected, "{response}");
        }
    }

    #[test]
    fn ui_redaction_clears_secret_sets_has_password_and_endpoint_change_blocks_forwarding() {
        let mut raw = crate::types::AppSettings::default();
        raw.smart_plug.enabled = true;
        raw.smart_plug.provider = "shelly".into();
        raw.smart_plug.host = "https://plug1.local".into();
        raw.smart_plug.port = Some(443);
        raw.smart_plug.password = Some("super-secret-token".into());

        let sanitized = super::redact_settings_for_ui(&raw);
        assert!(sanitized.smart_plug.password.is_none());
        assert_eq!(sanitized.smart_plug.has_password, Some(true));
        let json = serde_json::to_string(&sanitized).unwrap();
        assert!(!json.contains("super-secret-token"));
        assert!(!json.contains("[REDACTED]"));

        // Different host/port must NOT match saved canonical target for stored-secret reuse
        let mut changed_host = sanitized.smart_plug.clone();
        changed_host.host = "https://attacker.local".into();
        assert_ne!(
            super::smart_plug::canonical_smart_plug_target(&changed_host),
            super::smart_plug::canonical_smart_plug_target(&raw.smart_plug)
        );

        let same_target = sanitized.smart_plug.clone();
        assert_eq!(
            super::smart_plug::canonical_smart_plug_target(&same_target),
            super::smart_plug::canonical_smart_plug_target(&raw.smart_plug)
        );
    }

    #[test]
    fn enterprise_opt_out_gate_blocks_queued_send_and_discards_inflight_completion() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc, Barrier,
        };

        let gate = Arc::new(super::EnterpriseNetGate::new(true, 1));
        let send_calls = Arc::new(AtomicUsize::new(0));

        // 1) Deterministic barrier interleaving: worker snapshots gen=1, waits at barrier while
        // opt_out commits (setting active=false, gen=2), then worker attempts admit_and_send.
        let b_snap = Arc::new(Barrier::new(2));
        let b_opt = Arc::new(Barrier::new(2));
        let g1 = gate.clone();
        let c1 = send_calls.clone();
        let bs = b_snap.clone();
        let bo = b_opt.clone();

        let queued_worker = std::thread::spawn(move || {
            let snap_gen = 1;
            bs.wait(); // snapshot taken before opt-out
            bo.wait(); // wait for opt-out to commit
            g1.admit_and_send(snap_gen, || {
                c1.fetch_add(1, Ordering::SeqCst);
                Ok(())
            })
        });

        b_snap.wait();
        gate.set_state(false, 2);
        b_opt.wait();

        let queued_res = queued_worker.join().unwrap();
        assert!(queued_res.is_err());
        assert_eq!(send_calls.load(Ordering::SeqCst), 0);

        // 2) Already-in-flight request finishes after opt-out: gate.is_admitted(1) is false so
        // response commit MUST be discarded.
        let gate2 = Arc::new(super::EnterpriseNetGate::new(true, 1));
        let b_inflight_start = Arc::new(Barrier::new(2));
        let b_inflight_end = Arc::new(Barrier::new(2));
        let g2 = gate2.clone();
        let bis = b_inflight_start.clone();
        let bie = b_inflight_end.clone();

        let inflight_worker = std::thread::spawn(move || {
            let snap_gen = 1;
            let res = g2.admit_and_send(snap_gen, || {
                bis.wait(); // now inside in-flight network call
                bie.wait(); // wait until opt-out happens mid-flight
                Ok("ok-from-server")
            });
            // Caller checks admission/generation before committing state
            res.is_ok() && g2.is_admitted(snap_gen)
        });

        b_inflight_start.wait();
        gate2.set_state(false, 2);
        b_inflight_end.wait();

        let should_commit = inflight_worker.join().unwrap();
        assert!(!should_commit);

        // 3) Pre-enrollment admission rejects stale generation, and post-enroll result helper
        // returns ok:false + current personal settings when local opt-out occurred during initial heartbeat
        let pre_gate = Arc::new(super::EnterpriseNetGate::new(false, 5));
        assert!(pre_gate.admit_pre_enroll(4, || Ok(())).is_err());
        assert!(pre_gate.admit_pre_enroll(5, || Ok(())).is_ok());

        let tmp = std::env::temp_dir().join("wattpulse_test_post_enroll_race");
        let _ = std::fs::remove_dir_all(&tmp);
        let mut store = super::EnergyStore::open(&tmp).expect("open store");
        store.settings_mut().enterprise.app_mode = "enterprise_employee".into();
        let enroll_gen = store.bump_enterprise_generation();
        // Simulate local opt-out happening while initial heartbeat is in flight
        store.enterprise_local_opt_out_checked().expect("opt out");
        let res = super::finalize_post_enroll_result(&store, enroll_gen);
        assert!(!res.ok);
        assert_eq!(
            res.settings.as_ref().map(|s| s.enterprise.app_mode.as_str()),
            Some("personal")
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }
}

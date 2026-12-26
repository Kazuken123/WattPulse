#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app_catalog;
mod automation;
mod db;
mod hud;
mod savings;
mod sensors;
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

use automation::{PowerAutomationEngine, WindowsSystemController};
use db::EnergyStore;
use hud::{HudEvent, HudRenderData, NativeHudHandle};
use sensors::TelemetryCollector;
use smart_plug::{poll_smart_plug, to_live_status, SmartPlugTestResult};
use types::{
    AppSettings, CalibrationRecord, HudPosition, InitialStatePayload, LiveSnapshot,
    SmartPlugLiveStatus, SmartPlugSettings, TaskManagerSyncStatus,
};

struct AppCore {
    store: EnergyStore,
    automation: PowerAutomationEngine,
    latest_snapshot: Option<LiveSnapshot>,
    latest_smart_plug: Option<SmartPlugLiveStatus>,
}

struct SharedState {
    core: Arc<Mutex<AppCore>>,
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

fn mode_accent_argb(mode: &str) -> u32 {
    match mode {
        "freedom" => 0xFFFF9F0A,
        "eco" => 0xFF30D158,
        "ultra" => 0xFF38BDF8,
        _ => 0xFF0A84FF,
    }
}

fn build_hud_render_data(settings: &AppSettings, snap: Option<&LiveSnapshot>) -> HudRenderData {
    let mode_id = snap
        .and_then(|s| s.automation.as_ref().map(|a| a.effective_mode.as_str()))
        .unwrap_or(settings.power_automation.active_mode.as_str());

    let mut d = HudRenderData {
        visible: settings.hud_visible,
        expanded: settings.hud_expanded,
        click_through: settings.hud_click_through,
        light_theme: settings.theme == "light",
        idle_opacity: settings.hud_idle_opacity,
        active_opacity: settings.hud_opacity,
        width: settings.hud_width.clamp(340, 540),
        saved_pos: settings.hud_position.as_ref().map(|p| (p.x, p.y)),
        mode_accent_argb: mode_accent_argb(mode_id),
        ..Default::default()
    };

    if let Some(s) = snap {
        d.wall_watts = s.wall_watts;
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
                        let _ = app.emit("wattpulse:settings", &s);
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

#[tauri::command]
fn get_initial_state(state: tauri::State<'_, SharedState>) -> Result<InitialStatePayload, String> {
    let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
    let history = core.store.build_initial_history_payload();
    let mut snapshot = core.latest_snapshot.clone();
    if let Some(ref mut snap) = snapshot {
        core.store.strip_sent_icons_from_snapshot(snap);
    }
    Ok(InitialStatePayload {
        settings: core.store.settings().clone(),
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
        let saved = core.store.update_settings_from_value(patch);
        let hud_data = build_hud_render_data(&saved, core.latest_snapshot.as_ref());
        (saved, hud_data)
    };
    if startup_changed {
        sync_startup(saved.launch_at_startup);
    }
    state.hud.update(hud_data);
    let _ = app.emit("wattpulse:settings", &saved);
    Ok(saved)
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
    let (saved, hud_data) = {
        let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
        core.store.settings_mut().power_automation.active_mode = mode.clone();
        core.store.save_settings();
        let settings_clone = core.store.settings().clone();
        core.automation.apply_mode(&mode, &settings_clone, None);
        let hd = build_hud_render_data(&settings_clone, core.latest_snapshot.as_ref());
        (settings_clone, hd)
    };
    state.hud.update(hud_data);
    let _ = app.emit("wattpulse:settings", &saved);
    Ok(ModeResult { ok: true, mode })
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
    let _ = app.emit("wattpulse:settings", &saved);
    Ok(saved)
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
    let _ = app.emit("wattpulse:settings", &saved);
    Ok(saved)
}

#[tauri::command]
fn test_smart_plug(cfg: SmartPlugSettings) -> SmartPlugTestResult {
    poll_smart_plug(&cfg)
}

#[derive(Serialize)]
struct OkResult {
    ok: bool,
}

#[tauri::command]
fn trigger_monitor_off(state: tauri::State<'_, SharedState>) -> Result<OkResult, String> {
    let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
    let ok = core.automation.trigger_monitor_off();
    Ok(OkResult { ok })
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
    let _ = app.emit("wattpulse:settings", &saved);
    Ok(saved)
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
    let _ = app.emit("wattpulse:settings", &saved);
    Ok(saved)
}

#[tauri::command]
async fn sync_task_manager_quick(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
) -> Result<TaskManagerSyncStatus, String> {
    let core_arc = state.core.clone();
    let app_clone = app.clone();

    tauri::async_runtime::spawn_blocking(move || {
        let mut payload = srum::collect_windows_eventlog_backfill(30);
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
        let hd = build_hud_render_data(&s, core.latest_snapshot.as_ref());
        (s, hd)
    };
    state.hud.update(hud_data);
    let _ = app.emit("wattpulse:settings", &saved);
    Ok(saved.hud_visible)
}

#[tauri::command]
fn snap_hud_top_right(app: AppHandle, state: tauri::State<'_, SharedState>) -> Result<(), String> {
    let (saved, hud_data) = {
        let mut core = state.core.lock().map_err(|_| "lock poisoned".to_string())?;
        core.store.settings_mut().hud_position = None;
        core.store.save_settings();
        let s = core.store.settings().clone();
        let hd = build_hud_render_data(&s, core.latest_snapshot.as_ref());
        (s, hd)
    };
    state.hud.update(hud_data);
    state.hud.snap_top_right();
    let _ = app.emit("wattpulse:settings", &saved);
    Ok(())
}

#[tauri::command]
fn set_hud_awake(state: tauri::State<'_, SharedState>, awake: bool) {
    state.hud.set_awake(awake);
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
        let hd = build_hud_render_data(&s, core.latest_snapshot.as_ref());
        (s, hd)
    };
    state.hud.update(hud_data);
    let _ = app.emit("wattpulse:settings", &saved);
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
        let hd = build_hud_render_data(&s, core.latest_snapshot.as_ref());
        (s, hd)
    };
    state.hud.update(hud_data);
    let _ = app.emit("wattpulse:settings", &saved);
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
        let hd = build_hud_render_data(&s, core.latest_snapshot.as_ref());
        (s, hd)
    };
    state.hud.update(hud_data);
    let _ = app.emit("wattpulse:settings", &saved);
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
    let store = EnergyStore::open(&data_dir).expect("Failed to open WattPulse SQLite database");
    let init_settings = store.settings().clone();
    sync_startup(init_settings.launch_at_startup);

    let automation = PowerAutomationEngine::new(Box::new(WindowsSystemController));
    let core = Arc::new(Mutex::new(AppCore {
        store,
        automation,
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
                build_hud_render_data(g.store.settings(), None)
            };
            let core_hud_cb = core_for_setup.clone();
            let app_hud_cb = app_handle.clone();
            let hud_handle = Arc::new(NativeHudHandle::spawn(init_hud_data, move |ev| {
                match ev {
                    HudEvent::OpenDashboard => open_or_focus_dashboard(&app_hud_cb),
                    HudEvent::PositionSaved(x, y) => {
                        if let Ok(mut c) = core_hud_cb.lock() {
                            c.store.settings_mut().hud_position = Some(HudPosition { x, y });
                            c.store.save_settings();
                            let s = c.store.settings().clone();
                            let _ = app_hud_cb.emit("wattpulse:settings", &s);
                        }
                    }
                    HudEvent::WidthChanged(w) => {
                        if let Ok(mut c) = core_hud_cb.lock() {
                            c.store.settings_mut().hud_width = w;
                            c.store.save_settings();
                            let s = c.store.settings().clone();
                            let _ = app_hud_cb.emit("wattpulse:settings", &s);
                        }
                    }
                    HudEvent::ToggleExpanded(exp) => {
                        if let Ok(mut c) = core_hud_cb.lock() {
                            c.store.settings_mut().hud_expanded = exp;
                            c.store.save_settings();
                            let s = c.store.settings().clone();
                            let hd = build_hud_render_data(&s, c.latest_snapshot.as_ref());
                            drop(c);
                            if let Some(st) = app_hud_cb.try_state::<SharedState>() {
                                st.hud.update(hd);
                            }
                            let _ = app_hud_cb.emit("wattpulse:settings", &s);
                        }
                    }
                    HudEvent::ToggleVisibleHotkey => {
                        if let Ok(mut c) = core_hud_cb.lock() {
                            let next = !c.store.settings().hud_visible;
                            c.store.settings_mut().hud_visible = next;
                            c.store.save_settings();
                            let s = c.store.settings().clone();
                            let hd = build_hud_render_data(&s, c.latest_snapshot.as_ref());
                            drop(c);
                            if let Some(st) = app_hud_cb.try_state::<SharedState>() {
                                st.hud.update(hd);
                            }
                            let _ = app_hud_cb.emit("wattpulse:settings", &s);
                        }
                    }
                }
            }));
            hud_handle.attach_app(app_handle.clone());

            app.manage(SharedState {
                core: core_for_setup.clone(),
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
            let mi_sep3 = PredefinedMenuItem::separator(app)?;
            let mi_quit = MenuItem::with_id(app, "quit", "Thoát WattPulse", true, None::<&str>)?;

            let menu = Menu::with_items(
                app,
                &[
                    &mi_open, &mi_sep1, &mi_m_free, &mi_m_bal, &mi_m_eco, &mi_m_ult, &mi_sep2,
                    &mi_hud, &mi_snap, &mi_sep3, &mi_quit,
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
                            let (saved, hd) = {
                                let mut c = st.core.lock().unwrap();
                                c.store.settings_mut().power_automation.active_mode = mode.clone();
                                c.store.save_settings();
                                let sc = c.store.settings().clone();
                                c.automation.apply_mode(&mode, &sc, None);
                                let hd = build_hud_render_data(&sc, c.latest_snapshot.as_ref());
                                (sc, hd)
                            };
                            st.hud.update(hd);
                            let _ = app.emit("wattpulse:settings", &saved);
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
                                let hd = build_hud_render_data(&sc, c.latest_snapshot.as_ref());
                                (sc, hd)
                            };
                            st.hud.update(hd);
                            let _ = app.emit("wattpulse:settings", &saved);
                        }
                    }
                    "snap_hud" => {
                        if let Some(st) = app.try_state::<SharedState>() {
                            let (saved, hd) = {
                                let mut c = st.core.lock().unwrap();
                                c.store.settings_mut().hud_position = None;
                                c.store.save_settings();
                                let sc = c.store.settings().clone();
                                let hd = build_hud_render_data(&sc, c.latest_snapshot.as_ref());
                                (sc, hd)
                            };
                            st.hud.update(hd);
                            st.hud.snap_top_right();
                            let _ = app.emit("wattpulse:settings", &saved);
                        }
                    }
                    "quit" => {
                        if let Some(st) = app.try_state::<SharedState>() {
                            st.quitting.store(true, Ordering::SeqCst);
                            if let Ok(mut c) = st.core.lock() {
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
                        let cfg = core_sp
                            .lock()
                            .ok()
                            .map(|c| c.store.settings().smart_plug.clone())
                            .unwrap_or_default();
                        if cfg.enabled && !cfg.host.trim().is_empty() {
                            let res = poll_smart_plug(&cfg);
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

                    // Brief prime delay for PDH deltas
                    thread::sleep(Duration::from_millis(350));

                    while !quit_t.load(Ordering::Relaxed) {
                        let raw = collector.collect_tick();

                        let (emit_snap, hud_data, maybe_hist, maybe_settings, backfill_wall_cat) = {
                            let mut core = match core_t.lock() {
                                Ok(g) => g,
                                Err(_) => break,
                            };

                            let AppCore {
                                ref mut store,
                                ref mut automation,
                                ref mut latest_snapshot,
                                ref latest_smart_plug,
                            } = *core;

                            let sp_fresh = latest_smart_plug.clone().filter(|sp| {
                                sp.enabled
                                    && sp.connected
                                    && sp
                                        .last_updated_ts
                                        .map(|ts| Local::now().timestamp_millis() - ts < 15_000)
                                        .unwrap_or(false)
                            });

                            let mut snap = store.record_tick(&raw, sp_fresh);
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

                            snap.automation = Some(auto_out.automation);
                            snap.budget = Some(auto_out.budget);
                            snap.savings = Some(savings_summary);

                            let hd = build_hud_render_data(store.settings(), Some(&snap));
                            let backfill_meta = if !initial_backfill_done {
                                Some((snap.wall_watts, snap.category_watts.clone()))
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

                            (emit_snap, hd, hist_emit, settings_emit, backfill_meta)
                        };

                        // Always update Native Win32 HUD (takes ~0.2ms, zero WebView2!)
                        hud_t.update(hud_data);

                        // Only emit IPC events if React Dashboard WebView2 is actually open
                        if let Some(snap_ipc) = emit_snap {
                            let _ = app_t.emit("wattpulse:tick", &snap_ipc);
                            if let Some(h) = maybe_hist {
                                let _ = app_t.emit("wattpulse:history", &h);
                            }
                            if let Some(s) = maybe_settings {
                                let _ = app_t.emit("wattpulse:settings", &s);
                            }
                        }

                        // Background 30-day Windows Event Log + MuiCache icon sync once after startup
                        if let Some((wall_w, cat_w)) = backfill_wall_cat {
                            initial_backfill_done = true;
                            let core_bf = core_t.clone();
                            let app_bf = app_t.clone();
                            let dash_bf = dash_t.clone();
                            thread::spawn(move || {
                                let mut payload = srum::collect_windows_eventlog_backfill(30);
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
            run_baseline_calibration,
            send_test_notification,
            dismiss_alert,
            restore_dismissed_alerts,
            sync_task_manager_quick,
            sync_task_manager_srum,
            open_dashboard,
            toggle_hud,
            snap_hud_top_right,
            set_hud_awake,
            set_hud_width,
            set_hud_click_through,
            set_hud_expanded,
            window_minimize,
            window_maximize,
            window_close_to_tray,
            export_history_csv,
            reset_history,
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
}

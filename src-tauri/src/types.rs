use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct CategoryWatts {
    pub compute: f64,
    pub display: f64,
    pub peripheral: f64,
    pub system: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HardwareComponent {
    pub id: String,
    pub name: String,
    pub category: String, // compute | display | peripheral | system
    pub sub_type: String,
    pub connection_type: String,
    pub watts: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_watts: Option<f64>,
    pub max_watts: f64,
    pub source: String, // sensor | usb-spec | estimated | custom
    pub status: String, // active | idle | standby | disconnected
    pub details: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vid_pid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub battery_pct: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub override_watts: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

impl Default for HardwareComponent {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            category: "system".into(),
            sub_type: "system".into(),
            connection_type: "Internal".into(),
            watts: 0.0,
            base_watts: None,
            max_watts: 0.0,
            source: "estimated".into(),
            status: "active".into(),
            details: String::new(),
            vid_pid: None,
            battery_pct: None,
            override_watts: None,
            enabled: Some(true),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct CustomAccessory {
    pub id: String,
    pub name: String,
    pub category: String,
    pub sub_type: String,
    pub watts: f64,
    pub enabled: bool,
    pub details: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AppLiveMetric {
    pub app_key: String,
    pub name: String,
    pub exe_name: String,
    pub exe_path: String,
    pub watts: f64,
    pub cpu_watts: f64,
    pub gpu_watts: f64,
    pub cpu_pct: f64,
    pub gpu_pct: f64,
    pub ram_mb: f64,
    pub is_foreground: bool,
    pub window_title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_base64: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SmartPlugSettings {
    pub enabled: bool,
    pub provider: String, // shelly | tapo | generic-http
    pub host: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub json_power_path: Option<String>,
    pub poll_interval_sec: u32,
}

impl Default for SmartPlugSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: "shelly".into(),
            host: String::new(),
            port: Some(80),
            username: Some(String::new()),
            password: Some(String::new()),
            json_power_path: Some("apower".into()),
            poll_interval_sec: 2,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SmartPlugLiveStatus {
    pub enabled: bool,
    pub connected: bool,
    pub provider_label: String,
    pub wall_watts: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voltage_v: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_a: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub residual_watts: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_updated_ts: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BudgetSettings {
    pub enabled: bool,
    pub monthly_goal_type: String, // vnd | kwh
    pub monthly_goal_vnd: f64,
    pub monthly_goal_kwh: f64,
    pub daily_cap_strategy: String, // adaptive | even
    pub daily_time_cap_enabled: bool,
    pub daily_time_cap_hours: f64,
    pub auto_eco_on_daily_cap: bool,
    pub notify_enabled: bool,
    pub notify_daily80: bool,
    pub notify_daily100: bool,
    pub notify_time_cap: bool,
    pub notify_monthly_and_tier: bool,
    pub notify_waste_vampire: bool,
    pub dismissed_alert_ids: Vec<String>,
}

impl Default for BudgetSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            monthly_goal_type: "vnd".into(),
            monthly_goal_vnd: 150_000.0,
            monthly_goal_kwh: 60.0,
            daily_cap_strategy: "adaptive".into(),
            daily_time_cap_enabled: true,
            daily_time_cap_hours: 8.0,
            auto_eco_on_daily_cap: false,
            notify_enabled: true,
            notify_daily80: true,
            notify_daily100: true,
            notify_time_cap: true,
            notify_monthly_and_tier: true,
            notify_waste_vampire: true,
            dismissed_alert_ids: Vec::new(),
        }
    }
}

pub fn default_protected_apps() -> Vec<String> {
    vec![
        "windows-system",
        "windows-defender",
        "wattpulse",
        "explorer",
        "nvidia",
        "antigravity",
        "vscode",
        "chrome",
        "msedge",
        "firefox",
        "opera",
        "discord",
        "zalo",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PowerAutomationSettings {
    pub active_mode: String, // freedom | balanced | eco | ultra
    pub allow_refresh_rate_switch: bool,
    pub auto_game_boost: bool,
    pub auto_boost_render: bool,
    pub auto_boost_video: bool,
    pub custom_boost_app_keys: Vec<String>,
    pub auto_saver_enabled: bool,
    pub auto_saver_action: String, // eco | freeze
    pub auto_monitor_off_enabled: bool,
    pub auto_sleep_in_ultra: bool,
    pub protected_app_keys: Vec<String>,
}

impl Default for PowerAutomationSettings {
    fn default() -> Self {
        Self {
            active_mode: "balanced".into(),
            allow_refresh_rate_switch: true,
            auto_game_boost: true,
            auto_boost_render: true,
            auto_boost_video: true,
            custom_boost_app_keys: Vec::new(),
            auto_saver_enabled: true,
            auto_saver_action: "eco".into(),
            auto_monitor_off_enabled: true,
            auto_sleep_in_ultra: false,
            protected_app_keys: default_protected_apps(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ComponentOverride {
    pub watts: Option<f64>,
    pub enabled: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct HudPosition {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EnterprisePolicy {
    pub tariff_mode: String, // fixed | evn-5-tier | evn-6-tier
    pub fixed_rate_vnd: f64,
    pub vat_percent: f64,
    pub telemetry_interval_sec: u32,
    pub privacy_tier: String, // tier1_energy_only | tier2_categories | tier3_detailed
    pub lock_employee_settings: bool,
    pub require_admin_to_unenroll: bool,
    pub offline_alert_minutes: u32,
    pub updated_at: i64,
}

impl Default for EnterprisePolicy {
    fn default() -> Self {
        Self {
            tariff_mode: "fixed".into(),
            fixed_rate_vnd: 3200.0,
            vat_percent: 8.0,
            telemetry_interval_sec: 30,
            privacy_tier: "tier1_energy_only".into(),
            lock_employee_settings: true,
            require_admin_to_unenroll: true,
            offline_alert_minutes: 15,
            updated_at: 0,
        }
    }
}

/// Non-secret Enterprise mode metadata synced to UI.
/// Security invariant:
/// - Employee write-only `device_token` is stored ONLY in SQLite meta (`enterprise_device_token`)
///   and NEVER exposed in AppSettings IPC.
/// - Admin session tokens are NEVER persisted in AppSettings or SQLite (RAM-only, revoked on logout).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EnterpriseSettings {
    pub app_mode: String, // unset | personal | enterprise_employee | enterprise_admin
    pub server_url: String,
    pub org_id: String,
    pub org_name: String,
    pub department: String,
    pub device_id: String,
    pub device_name: String,
    pub enrolled_at: Option<i64>,
    pub last_sync_ts: Option<i64>,
    pub last_sync_error: Option<String>,
    pub policy: EnterprisePolicy,
}

impl Default for EnterpriseSettings {
    fn default() -> Self {
        Self {
            app_mode: "unset".into(),
            server_url: String::new(),
            org_id: String::new(),
            org_name: String::new(),
            department: String::new(),
            device_id: String::new(),
            device_name: String::new(),
            enrolled_at: None,
            last_sync_ts: None,
            last_sync_error: None,
            policy: EnterprisePolicy::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub tariff_mode: String, // evn-5-tier | evn-6-tier | fixed
    pub fixed_rate_vnd: f64,
    pub vat_percent: f64,
    pub household_baseline_kwh: f64,
    pub billing_start_day: u32,
    pub assumed_daily_hours_for_forecast: f64,
    pub psu_efficiency: f64,
    pub psu_rated_watts: f64,
    pub smart_plug: SmartPlugSettings,
    pub theme: String, // dark | light
    pub hud_visible: bool,
    pub hud_expanded: bool,
    pub hud_click_through: bool,
    pub hud_opacity: f64,
    pub hud_idle_opacity: f64,
    pub hud_width: i32,
    pub hud_position: Option<HudPosition>,
    pub launch_at_startup: bool,
    pub power_automation: PowerAutomationSettings,
    pub budget: BudgetSettings,
    pub component_overrides: HashMap<String, ComponentOverride>,
    pub custom_accessories: Vec<CustomAccessory>,
    #[serde(default)]
    pub custom_app_categories: HashMap<String, String>,
    #[serde(default)]
    pub enterprise: EnterpriseSettings,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            tariff_mode: "evn-5-tier".into(),
            fixed_rate_vnd: 3500.0,
            vat_percent: 8.0,
            household_baseline_kwh: 150.0,
            billing_start_day: 1,
            assumed_daily_hours_for_forecast: 8.0,
            psu_efficiency: 0.9,
            psu_rated_watts: 650.0,
            smart_plug: SmartPlugSettings::default(),
            theme: "dark".into(),
            hud_visible: true,
            hud_expanded: false,
            hud_click_through: true,
            hud_opacity: 0.96,
            hud_idle_opacity: 0.35,
            hud_width: 412,
            hud_position: None,
            launch_at_startup: true,
            power_automation: PowerAutomationSettings::default(),
            budget: BudgetSettings::default(),
            component_overrides: HashMap::new(),
            custom_accessories: Vec::new(),
            custom_app_categories: HashMap::new(),
            enterprise: EnterpriseSettings::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct DetectedWasteApp {
    pub app_key: String,
    pub name: String,
    pub exe_name: String,
    pub live_watts: f64,
    pub monthly_vnd_impact: f64,
    pub sustained_sec: u64,
    pub mitigation: String, // none | eco | frozen
    pub is_protected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_base64: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AutomationLogItem {
    pub ts: i64,
    pub kind: String, // mode | saver | budget | display
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct WorkloadBucketStats {
    pub avg_wall_watts: f64,
    pub avg_cpu_watts: f64,
    pub avg_gpu_watts: f64,
    pub avg_display_watts: f64,
    pub avg_cpu_util: f64,
    pub avg_gpu_util: f64,
    pub samples: u64,
    pub last_updated_ts: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct CalibrationRecord {
    pub ts: i64,
    pub bucket_id: String,
    pub bucket_label: String,
    pub app_key: String,
    pub app_name: String,
    pub freedom_watts: f64,
    pub setup_watts: f64,
    pub saved_watts: f64,
    pub setup_mode: String,
    pub freedom_hz: u32,
    pub setup_hz: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct BaselineProfileState {
    pub setup_started_date_key: Option<String>,
    pub buckets: HashMap<String, WorkloadBucketStats>,
    pub setup_buckets: HashMap<String, WorkloadBucketStats>,
    pub app_buckets: HashMap<String, WorkloadBucketStats>,
    pub last_calibration: Option<CalibrationRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct LiveSavingsSummary {
    pub saved_watts_now: f64,
    pub baseline_wall_watts_now: f64,
    pub mode_and_hz_watts_now: f64,
    pub app_mitigation_watts_now: f64,
    pub monitor_off_watts_now: f64,
    pub current_bucket_id: String,
    pub current_bucket_label: String,
    pub calibration_source: String,
    pub calibrated_bucket_count: usize,
    pub today_saved_kwh: f64,
    pub today_saved_vnd: f64,
    pub today_baseline_kwh: f64,
    pub today_baseline_vnd: f64,
    pub today_saved_mode_kwh: f64,
    pub today_saved_app_kwh: f64,
    pub today_saved_monitor_kwh: f64,
    pub month_saved_kwh: f64,
    pub month_saved_vnd: f64,
    pub month_baseline_kwh: f64,
    pub month_baseline_vnd: f64,
    pub month_saved_pct: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calibrating: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calibration_step_label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ActiveAlertItem {
    pub id: String,
    pub title: String,
    pub body: String,
    pub severity: String, // warning | critical
    pub reminder_interval_min: u32,
    pub last_sent_ts: i64,
    pub next_remind_ts: i64,
    pub send_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AutomationLiveState {
    pub active_mode: String,
    pub effective_mode: String,
    pub game_boost_active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub boost_reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hud_scene: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hud_scene_app_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hud_preview_id: Option<String>,
    pub active_power_plan: String, // high | balanced | saver
    pub current_refresh_hz: u32,
    pub supported_refresh_rates: Vec<u32>,
    pub throttled_app_keys: Vec<String>,
    pub frozen_app_keys: Vec<String>,
    pub detected_waste_apps: Vec<DetectedWasteApp>,
    pub active_alerts: Vec<ActiveAlertItem>,
    pub estimated_saved_wh_today: f64,
    pub estimated_saved_vnd_today: f64,
    pub afk_waste_wh_today: f64,
    pub afk_waste_vnd_today: f64,
    pub recent_logs: Vec<AutomationLogItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct BudgetProgressSummary {
    pub enabled: bool,
    pub monthly_goal_vnd: f64,
    pub monthly_goal_kwh: f64,
    pub month_spent_vnd: f64,
    pub month_spent_kwh: f64,
    pub month_pct: f64,
    pub daily_cap_vnd: f64,
    pub daily_cap_kwh: f64,
    pub today_spent_vnd: f64,
    pub today_spent_kwh: f64,
    pub today_pct: f64,
    pub daily_time_cap_sec: f64,
    pub today_active_sec: f64,
    pub today_time_pct: f64,
    pub status: String, // safe | warning | exceeded
    pub next_tier_label: Option<String>,
    pub kwh_to_next_tier: Option<f64>,
    pub next_tier_rate_vnd: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct BatteryTelemetry {
    pub present: bool,
    pub ac_online: bool,
    pub charging: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub percent: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discharge_watts: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub charge_watts: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system_input_watts: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RawSensorTick {
    pub ts: i64,
    pub cpu_watts: f64,
    pub cpu_sensor_real: bool,
    pub cpu_util_pct: f64,
    pub cpu_temp_c: f64,
    pub gpu_watts: f64,
    pub gpu_sensor_real: bool,
    pub gpu_util_pct: f64,
    pub gpu_video_encode_pct: f64,
    pub gpu_video_decode_pct: f64,
    pub gpu_temp_c: f64,
    pub ram_watts: f64,
    pub ram_used_gb: f64,
    pub ram_total_gb: f64,
    pub disk_pct: f64,
    pub dc_internal_watts: f64,
    pub display_watts: f64,
    pub idle_sec: f64,
    pub user_active: bool,
    pub foreground_app_key: String,
    pub foreground_title: String,
    pub is_fullscreen_app: bool,
    pub active_power_plan: String,
    pub current_refresh_hz: u32,
    pub supported_refresh_rates: Vec<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub battery: Option<BatteryTelemetry>,
    pub components: Vec<HardwareComponent>,
    pub apps: Vec<AppLiveMetric>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct LiveSnapshot {
    pub ts: i64,
    pub wall_watts: f64,
    pub dc_internal_watts: f64,
    pub psu_loss_watts: f64,
    pub psu_efficiency: f64,
    pub display_watts: f64,
    pub peripheral_watts: f64,
    pub category_watts: CategoryWatts,
    pub cpu_watts: f64,
    pub cpu_sensor_real: bool,
    pub cpu_util_pct: f64,
    pub cpu_temp_c: f64,
    pub gpu_watts: f64,
    pub gpu_sensor_real: bool,
    pub gpu_util_pct: f64,
    pub gpu_temp_c: f64,
    pub ram_used_gb: f64,
    pub ram_total_gb: f64,
    pub disk_pct: f64,
    pub user_active: bool,
    pub foreground_app_key: String,
    pub foreground_title: String,
    pub components: Vec<HardwareComponent>,
    pub apps: Vec<AppLiveMetric>,
    pub today_kwh: f64,
    pub today_cost_vnd: f64,
    pub today_active_sec: f64,
    pub month_kwh: f64,
    pub month_cost_vnd: f64,
    pub month_active_sec: f64,
    pub billing_cycle_label: String,
    pub current_rate_vnd_per_kwh: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub savings: Option<LiveSavingsSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub automation: Option<AutomationLiveState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget: Option<BudgetProgressSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub smart_plug: Option<SmartPlugLiveStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub battery: Option<BatteryTelemetry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct HourAppAccumulated {
    pub app_key: String,
    pub name: String,
    pub exe_name: String,
    pub kwh: f64,
    pub foreground_sec: f64,
    pub background_sec: f64,
    pub peak_watts: f64,
    pub cpu_kwh: f64,
    pub gpu_kwh: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct HourBucket {
    pub hour: u32,
    pub kwh: f64,
    pub active_sec: f64,
    pub samples: u64,
    pub sum_watts: f64,
    pub peak_watts: f64,
    pub category_kwh: CategoryWatts,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub apps: Option<HashMap<String, HourAppAccumulated>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live_sec: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backfilled_sec: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AppAccumulated {
    pub app_key: String,
    pub name: String,
    pub exe_name: String,
    pub kwh: f64,
    pub foreground_sec: f64,
    pub background_sec: f64,
    pub peak_watts: f64,
    pub sum_watts: f64,
    pub samples: u64,
    pub cpu_kwh: f64,
    pub gpu_kwh: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct DayRecord {
    pub date: String,
    pub kwh: f64,
    pub active_sec: f64,
    pub total_tracked_sec: f64,
    pub samples: u64,
    pub sum_watts: f64,
    pub peak_watts: f64,
    pub category_kwh: CategoryWatts,
    pub hours: Vec<HourBucket>,
    pub apps: HashMap<String, AppAccumulated>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved_kwh: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved_mode_kwh: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved_app_kwh: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved_monitor_kwh: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MinutePoint {
    pub ts: i64,
    pub label: String,
    pub watts: f64,
    pub kwh: f64,
    pub category_watts: CategoryWatts,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct TaskManagerSyncStatus {
    pub last_sync_ts: i64,
    pub mode: String, // quick | srum
    pub sessions_imported: usize,
    pub days_imported: usize,
    pub apps_imported: usize,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct HistoryPayload {
    pub days: Vec<DayRecord>,
    pub recent_minutes: Vec<MinutePoint>,
    pub app_icons: HashMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baseline_profile: Option<BaselineProfileState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_manager_sync: Option<TaskManagerSyncStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitialStatePayload {
    pub settings: AppSettings,
    pub snapshot: Option<LiveSnapshot>,
    pub history: HistoryPayload,
}

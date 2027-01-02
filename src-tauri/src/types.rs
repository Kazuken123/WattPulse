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
pub struct SleepTrackingSettings {
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_pc_sleep_watts: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calibrated_pc_sleep_watts: Option<f64>,
    pub external_monitor_standby_watts: f64,
    pub other_strip_watts: f64,
}

impl Default for SleepTrackingSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            custom_pc_sleep_watts: None,
            calibrated_pc_sleep_watts: None,
            external_monitor_standby_watts: 0.5,
            other_strip_watts: 0.0,
        }
    }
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub json_energy_path: Option<String>,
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
            json_energy_path: None,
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
    pub energy_kwh: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub energy_counter_kind: Option<String>, // "lifetime" | "daily"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub month_energy_kwh: Option<f64>,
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct StageProfileConfig {
    pub monitor_off_enabled: bool,
    pub monitor_off_min: u32,
    pub sleep_enabled: bool,
    pub sleep_after_min: u32,
    pub shutdown_enabled: bool,
    pub shutdown_after_min: u32,
}

impl Default for StageProfileConfig {
    fn default() -> Self {
        Self {
            monitor_off_enabled: true,
            monitor_off_min: 15,
            sleep_enabled: false,
            sleep_after_min: 20,
            shutdown_enabled: false,
            shutdown_after_min: 30,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct IdleProfileSet {
    pub default: StageProfileConfig,
    pub game: StageProfileConfig,
    pub render: StageProfileConfig,
    pub ai: StageProfileConfig,
}

impl Default for IdleProfileSet {
    fn default() -> Self {
        Self {
            default: StageProfileConfig {
                monitor_off_enabled: true,
                monitor_off_min: 15,
                sleep_enabled: false,
                sleep_after_min: 20,
                shutdown_enabled: false,
                shutdown_after_min: 30,
            },
            game: StageProfileConfig {
                monitor_off_enabled: true,
                monitor_off_min: 10,
                sleep_enabled: false,
                sleep_after_min: 30,
                shutdown_enabled: false,
                shutdown_after_min: 45,
            },
            render: StageProfileConfig {
                monitor_off_enabled: true,
                monitor_off_min: 10,
                sleep_enabled: false,
                sleep_after_min: 30,
                shutdown_enabled: false,
                shutdown_after_min: 60,
            },
            ai: StageProfileConfig {
                monitor_off_enabled: true,
                monitor_off_min: 10,
                sleep_enabled: false,
                sleep_after_min: 30,
                shutdown_enabled: false,
                shutdown_after_min: 60,
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct KeepAwakeAppRule {
    pub app_key: String,
    pub name: String,
    pub exe_hint: String,
    pub enabled: bool,
    pub allow_audio: bool,
    pub allow_video: bool,
    pub allow_presentation: bool,
}

impl Default for KeepAwakeAppRule {
    fn default() -> Self {
        Self {
            app_key: String::new(),
            name: String::new(),
            exe_hint: String::new(),
            enabled: true,
            allow_audio: true,
            allow_video: true,
            allow_presentation: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct KeepAwakeSchedule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub start_time: String, // "HH:mm"
    pub end_time: String,   // "HH:mm"
    pub days_of_week: Vec<u8>, // 1=Mon..7=Sun
}

impl Default for KeepAwakeSchedule {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            enabled: true,
            start_time: "19:00".into(),
            end_time: "21:30".into(),
            days_of_week: vec![1, 2, 3, 4, 5, 6, 7],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct AppStageOverride {
    pub app_key: String,
    pub name: String,
    pub enabled: bool,
    pub profile: StageProfileConfig,
}

impl Default for AppStageOverride {
    fn default() -> Self {
        Self {
            app_key: String::new(),
            name: String::new(),
            enabled: true,
            profile: StageProfileConfig::default(),
        }
    }
}

// Legacy protectedAppKeys governs process mitigation, not media consent. A
// null or malformed container from older settings must not create new media
// rules or cause the entire AppSettings record to be discarded.
fn deserialize_idle_policy<'de, D>(deserializer: D) -> Result<IdleAutomationPolicy, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    if !value.is_object() {
        return Ok(IdleAutomationPolicy::default());
    }
    serde_json::from_value(value).map_err(serde::de::Error::custom)
}

fn deserialize_keep_awake_apps<'de, D>(deserializer: D) -> Result<Vec<KeepAwakeAppRule>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let mut value = serde_json::Value::deserialize(deserializer)?;
    let Some(rules) = value.as_array_mut() else {
        return Ok(Vec::new());
    };
    for rule in rules {
        let Some(fields) = rule.as_object_mut() else {
            return Ok(Vec::new());
        };
        if !fields.get("appKey").and_then(serde_json::Value::as_str)
            .is_some_and(|key| !key.trim().is_empty()) {
            return Ok(Vec::new());
        }
        // A partially persisted rule has no implied consent: every trigger
        // and the rule itself must be explicitly true. Preserve explicit false.
        for key in ["enabled", "allowAudio", "allowVideo", "allowPresentation"] {
            fields.entry(key).or_insert(serde_json::Value::Bool(false));
        }
    }
    // A malformed rule list is not an opt-in. Fail closed while retaining
    // the rest of the settings, including a disabled idle policy.
    Ok(serde_json::from_value(value).unwrap_or_default())
}

/// Fixed-struct + Vec idle policy stored cleanly under `PowerAutomationSettings.idlePolicy`
/// so `db.rs`'s `merge_json` handles nested structs, arrays, and Option nulls without modification.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct IdleAutomationPolicy {
    pub enabled: bool,
    pub use_custom_policy: bool,
    pub dry_run: bool,
    pub keep_system_awake_for_compute: bool,
    pub keep_system_awake_for_orca: bool,
    pub protect_unsaved_work: bool,
    pub block_on_ambiguous_workload: bool,
    pub one_shot_until_ms: Option<i64>,
    pub one_shot_label: Option<String>,
    #[serde(default, deserialize_with = "deserialize_keep_awake_apps")]
    pub keep_awake_apps: Vec<KeepAwakeAppRule>,
    pub schedules: Vec<KeepAwakeSchedule>,
    pub profiles: IdleProfileSet,
    pub app_overrides: Vec<AppStageOverride>,
    pub unsaved_work_app_keys: Vec<String>,
}

impl Default for IdleAutomationPolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            use_custom_policy: false,
            dry_run: false,
            keep_system_awake_for_compute: false,
            keep_system_awake_for_orca: false,
            protect_unsaved_work: true,
            block_on_ambiguous_workload: true,
            one_shot_until_ms: None,
            one_shot_label: None,
            keep_awake_apps: Vec::new(),
            schedules: Vec::new(),
            profiles: IdleProfileSet::default(),
            app_overrides: Vec::new(),
            unsaved_work_app_keys: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AppMediaActivitySample {
    pub app_key: String,
    pub name: String,
    pub audio_active: bool,
    pub audio_peak: f32,
    pub audio_muted: bool,
    pub gsmtc_playing: bool,
    pub gsmtc_is_video: bool,
    pub window_visible: bool,
    pub is_presentation_window: bool,
    pub video_decode_pct: f64,
    pub video_decode_attributed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct IdleBlockerItem {
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_key: Option<String>,
    pub label_vi: String,
    pub detail_vi: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct DerivedStageTimeline {
    pub monitor_off_at_min: Option<u32>,
    pub sleep_at_min: Option<u32>,
    pub shutdown_at_min: Option<u32>,
    pub relative_summary_vi: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct PendingPowerCountdown {
    pub action: String, // sleep | shutdown
    pub remaining_sec: u64,
    pub total_sec: u64,
    pub can_cancel: bool,
    pub can_snooze: bool,
    pub command_preview: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct SleepToShutdownCapability {
    pub supported: bool,
    pub code: String,
    pub reason_vi: String,
}

impl Default for SleepToShutdownCapability {
    fn default() -> Self {
        Self {
            supported: false,
            code: "unsupported_platform".into(),
            reason_vi: "Chưa kiểm tra khả năng hẹn giờ đánh thức từ Ngủ sang Tắt máy trên thiết bị này.".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct IdleAutomationLiveStatus {
    pub active_profile_id: String,
    pub active_profile_label: String,
    pub stage: String,
    pub effective_display_idle_sec: f64,
    pub next_action: Option<String>,
    pub seconds_until_next_action: Option<u64>,
    pub derived_timeline: DerivedStageTimeline,
    pub display_blockers: Vec<IdleBlockerItem>,
    pub system_blockers: Vec<IdleBlockerItem>,
    pub pending_countdown: Option<PendingPowerCountdown>,
    pub sleep_to_shutdown_capability: SleepToShutdownCapability,
    pub status_headline_vi: String,
    pub observed_media_apps: Vec<AppMediaActivitySample>,
    pub dry_run_active: bool,
    pub system_keep_awake_active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orca_power_status: Option<OrcaPowerStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_dry_run_event_vi: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum OrcaPowerStatus {
    Off,
    Starting,
    Idle,
    Holding,
    Battery,
    Unavailable,
    RequestFailed,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowsIdleTimers {
    pub scheme: Option<String>,
    pub plugged_in: Option<bool>,
    pub ac: WindowsIdleTimeouts,
    pub dc: WindowsIdleTimeouts,
    pub ac_system_required: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowsIdleTimeouts {
    pub display_sec: Option<u32>,
    pub normal_sleep_sec: Option<u32>,
    pub unattended_sleep_sec: Option<u32>,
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
    #[serde(default, deserialize_with = "deserialize_idle_policy")]
    pub idle_policy: IdleAutomationPolicy,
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
            idle_policy: IdleAutomationPolicy::default(),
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
    #[serde(default)]
    pub sleep_tracking: SleepTrackingSettings,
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
            sleep_tracking: SleepTrackingSettings::default(),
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub idle_status: Option<IdleAutomationLiveStatus>,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remaining_wh: Option<f64>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum CpuTempSource {
    IntelMsr,
    AmdSmn,
    ShmIntelMsr,
    ShmAmdSmn,
    AcpiZone,
    Hwmon,
    #[default]
    None,
}

impl CpuTempSource {
    pub fn is_package(self) -> bool {
        matches!(
            self,
            Self::IntelMsr | Self::AmdSmn | Self::ShmIntelMsr | Self::ShmAmdSmn | Self::Hwmon
        )
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum GpuTempSource {
    Nvml,
    Hwmon,
    #[default]
    None,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum GpuUtilSource {
    Nvml,
    PdhMatched,
    Drm,
    #[default]
    Unavailable,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ComputeProcessSample {
    pub pid: u32,
    pub exe_name: String,
    /// Nonzero Windows creation FILETIME encoded as 16 lowercase hexadecimal digits.
    pub creation_filetime: Option<String>,
    pub cpu_pct: f64,
    pub gpu_compute_pct: f64,
    pub gpu_encode_pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ThermalSample {
    pub ts: i64,
    pub cpu_c: Option<f64>,
    pub gpu_c: Option<f64>,
}

/// Local sensor handles must never enter IPC, logs or persisted history.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ThermalIds {
    pub cpu: String,
    pub gpu: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ThermalHistory {
    pub samples: std::collections::VecDeque<ThermalSample>,
    pub cpu_source: CpuTempSource,
    pub gpu_source: GpuTempSource,
    #[serde(skip)]
    pub ids: ThermalIds,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RawSensorTick {
    #[serde(skip)]
    pub foreground_process_activity: Option<ForegroundProcessActivity>,
    #[serde(skip)]
    pub thermal_ids: ThermalIds,
    pub ts: i64,
    pub cpu_watts: f64,
    pub cpu_sensor_real: bool,
    pub cpu_util_pct: f64,
    pub cpu_temp_c: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_temp_source: Option<CpuTempSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_temp_age_ms: Option<i64>,
    pub gpu_watts: f64,
    pub gpu_sensor_real: bool,
    pub gpu_util_pct: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_util_source: Option<GpuUtilSource>,
    pub gpu_video_encode_pct: f64,
    pub gpu_video_decode_pct: f64,
    pub gpu_temp_c: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_temp_source: Option<GpuTempSource>,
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
    pub display_off_confirmed: bool,
    pub presentation_mode_active: bool,
    pub media_activity: Vec<AppMediaActivitySample>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub compute_processes: Vec<ComputeProcessSample>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sleep_to_shutdown_capability: Option<SleepToShutdownCapability>,
    pub components: Vec<HardwareComponent>,
    pub apps: Vec<AppLiveMetric>,
}

/// Internal Windows readings for the visible, non-minimized foreground process.
#[derive(Debug, Clone, Copy)]
pub struct ForegroundProcessActivity {
    pub pid: u32,
    pub pid_creation_filetime: Option<u64>,
    pub cpu_pct: Option<f64>,
    pub gpu_3d_pct: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct LiveSnapshot {
    pub thermal_history: ThermalHistory,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_temp_source: Option<CpuTempSource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_temp_age_ms: Option<i64>,
    pub gpu_watts: f64,
    pub gpu_sensor_real: bool,
    pub gpu_util_pct: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_util_source: Option<GpuUtilSource>,
    pub gpu_temp_c: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_temp_source: Option<GpuTempSource>,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub today_sleep_sec: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub today_sleep_kwh: Option<f64>,
    pub month_kwh: f64,
    pub month_cost_vnd: f64,
    pub month_active_sec: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub month_sleep_sec: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub month_sleep_kwh: Option<f64>,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sleep_sec: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sleep_kwh: Option<f64>,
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
    pub sleep_sec: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sleep_kwh: Option<f64>,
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

#[cfg(test)]
mod provenance_serde_tests {
    use super::*;

    #[test]
    fn telemetry_source_enums_match_typescript_kebab_case_contract() {
        let cpu_cases = [
            (CpuTempSource::IntelMsr, "\"intel-msr\"", true),
            (CpuTempSource::AmdSmn, "\"amd-smn\"", true),
            (CpuTempSource::ShmIntelMsr, "\"shm-intel-msr\"", true),
            (CpuTempSource::ShmAmdSmn, "\"shm-amd-smn\"", true),
            (CpuTempSource::AcpiZone, "\"acpi-zone\"", false),
            (CpuTempSource::Hwmon, "\"hwmon\"", true),
            (CpuTempSource::None, "\"none\"", false),
        ];
        for (variant, expected_json, is_pkg) in cpu_cases {
            assert_eq!(serde_json::to_string(&variant).unwrap(), expected_json);
            assert_eq!(serde_json::from_str::<CpuTempSource>(expected_json).unwrap(), variant);
            assert_eq!(variant.is_package(), is_pkg);
        }

        let gpu_temp_cases = [
            (GpuTempSource::Nvml, "\"nvml\""),
            (GpuTempSource::Hwmon, "\"hwmon\""),
            (GpuTempSource::None, "\"none\""),
        ];
        for (variant, expected_json) in gpu_temp_cases {
            assert_eq!(serde_json::to_string(&variant).unwrap(), expected_json);
            assert_eq!(serde_json::from_str::<GpuTempSource>(expected_json).unwrap(), variant);
        }

        let gpu_util_cases = [
            (GpuUtilSource::Nvml, "\"nvml\""),
            (GpuUtilSource::PdhMatched, "\"pdh-matched\""),
            (GpuUtilSource::Drm, "\"drm\""),
            (GpuUtilSource::Unavailable, "\"unavailable\""),
        ];
        for (variant, expected_json) in gpu_util_cases {
            assert_eq!(serde_json::to_string(&variant).unwrap(), expected_json);
            assert_eq!(serde_json::from_str::<GpuUtilSource>(expected_json).unwrap(), variant);
        }
        assert_eq!(GpuUtilSource::default(), GpuUtilSource::Unavailable);
    }
}

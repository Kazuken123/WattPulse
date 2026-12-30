//! Cross-platform floating HUD seam.
//! - Windows (`windows.rs`): Pure Native Win32 + GDI+ `UpdateLayeredWindow` (0 WebView2).
//! - Linux & macOS (`cross_platform.rs`): Tauri floating always-on-top transparent `hud.html` window.

use crate::types::{CpuTempSource, GpuTempSource, GpuUtilSource};

mod mascot;
pub use mascot::HudMascot;
pub mod scene;
pub use scene::{HudBannerNotice, HudSceneKind, HudSceneTracker};

#[derive(Debug, Clone)]
pub struct HudRenderData {
    pub visible: bool,
    pub expanded: bool,
    pub click_through: bool,
    pub light_theme: bool,
    pub idle_opacity: f64,
    pub active_opacity: f64,
    pub width: i32,
    pub saved_pos: Option<(i32, i32)>,

    pub scene: HudSceneKind,
    pub scene_app_name: String,
    pub mascot: HudMascot,
    pub mode_label: String,
    pub auto_boost_active: bool,
    pub boost_reason: Option<String>,
    pub power_plan_label: String,
    pub refresh_hz: u32,
    pub banner: Option<HudBannerNotice>,

    pub wall_watts: f64,
    pub cpu_watts: f64,
    pub cpu_util_pct: f64,
    pub cpu_temp_c: f64,
    pub thermal_history: std::sync::Arc<crate::types::ThermalHistory>,
    pub cpu_temp_source: CpuTempSource,
    pub cpu_temp_age_ms: Option<i64>,
    pub gpu_watts: f64,
    pub gpu_util_pct: f64,
    pub gpu_util_source: GpuUtilSource,
    pub gpu_temp_c: f64,
    pub gpu_temp_source: GpuTempSource,
    pub ram_used_gb: f64,
    pub ram_total_gb: f64,
    pub gpu_encode_pct: f64,

    pub today_kwh: f64,
    pub today_vnd: f64,
    pub month_kwh: f64,
    pub month_vnd: f64,
    pub cycle_label: String,
    pub budget_status: String,

    pub saved_watts_now: f64,
    pub baseline_wall_watts: f64,
    pub today_saved_kwh: f64,
    pub today_saved_vnd: f64,
    pub month_saved_kwh: f64,
    pub month_saved_vnd: f64,

    pub cat_compute: f64,
    pub cat_display: f64,
    pub cat_peripheral: f64,
    pub cat_system: f64,
    pub top_app_name: String,
    pub top_app_watts: f64,
}

impl Default for HudRenderData {
    fn default() -> Self {
        Self {
            visible: true,
            expanded: false,
            click_through: true,
            light_theme: false,
            idle_opacity: 0.35,
            active_opacity: 0.96,
            width: 412,
            saved_pos: None,
            scene: HudSceneKind::Standard,
            scene_app_name: String::new(),
            mascot: HudMascot::default(),
            mode_label: "Cân bằng".into(),
            auto_boost_active: false,
            boost_reason: None,
            power_plan_label: "Balanced".into(),
            refresh_hz: 60,
            banner: None,
            wall_watts: 0.0,
            cpu_watts: 0.0,
            cpu_util_pct: 0.0,
            cpu_temp_c: 0.0,
            thermal_history: Default::default(),
            cpu_temp_source: CpuTempSource::None,
            cpu_temp_age_ms: None,
            gpu_watts: 0.0,
            gpu_util_pct: 0.0,
            gpu_util_source: GpuUtilSource::Unavailable,
            gpu_temp_c: 0.0,
            gpu_temp_source: GpuTempSource::None,
            ram_used_gb: 0.0,
            ram_total_gb: 0.0,
            gpu_encode_pct: 0.0,
            today_kwh: 0.0,
            today_vnd: 0.0,
            month_kwh: 0.0,
            month_vnd: 0.0,
            cycle_label: "Tháng này".into(),
            budget_status: "safe".into(),
            saved_watts_now: 0.0,
            baseline_wall_watts: 0.0,
            today_saved_kwh: 0.0,
            today_saved_vnd: 0.0,
            month_saved_kwh: 0.0,
            month_saved_vnd: 0.0,
            cat_compute: 0.0,
            cat_display: 0.0,
            cat_peripheral: 0.0,
            cat_system: 0.0,
            top_app_name: String::new(),
            top_app_watts: 0.0,
        }
    }
}

#[derive(Debug, Clone)]
pub enum HudEvent {
    OpenDashboard,
    #[cfg(windows)]
    DismissAlert(String),
    PositionSaved(i32, i32),
    WidthChanged(i32),
    ToggleExpanded(bool),
    ToggleVisibleHotkey,
}

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::{NativeHudHandle, Notifications};

#[cfg(not(target_os = "windows"))]
mod cross_platform;
#[cfg(not(target_os = "windows"))]
pub use cross_platform::NativeHudHandle;

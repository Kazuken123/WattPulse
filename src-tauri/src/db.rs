use chrono::{DateTime, Local, TimeZone, Timelike};
use rusqlite::{params, Connection};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::app_catalog::canonicalize_app_identity;
use crate::savings::TickSavingsEvaluation;
use crate::srum::{SrumParseResult, WindowsBackfillPayload};
use crate::tariff::{
    calculate_pc_electricity_cost, compute_psu_efficiency_at_load, get_current_billing_cycle,
    get_marginal_rate_vnd_per_kwh, kwh_to_vnd,
};
use crate::types::{
    AppAccumulated, AppLiveMetric, AppSettings, BaselineProfileState, CategoryWatts, DayRecord,
    HardwareComponent, HistoryPayload, HourAppAccumulated, HourBucket, LiveSavingsSummary,
    LiveSnapshot, MinutePoint, RawSensorTick, SmartPlugLiveStatus, TaskManagerSyncStatus,
};

pub fn local_date_key(ts_ms: i64) -> String {
    let dt: DateTime<Local> = Local
        .timestamp_millis_opt(ts_ms)
        .single()
        .unwrap_or_else(Local::now);
    dt.format("%Y-%m-%d").to_string()
}

pub fn create_empty_day(date: &str) -> DayRecord {
    let mut hours = Vec::with_capacity(24);
    for h in 0..24 {
        hours.push(HourBucket {
            hour: h,
            kwh: 0.0,
            active_sec: 0.0,
            samples: 0,
            sum_watts: 0.0,
            peak_watts: 0.0,
            category_kwh: CategoryWatts::default(),
            apps: None,
            source: None,
            live_sec: Some(0.0),
            backfilled_sec: Some(0.0),
        });
    }
    DayRecord {
        date: date.to_string(),
        kwh: 0.0,
        active_sec: 0.0,
        total_tracked_sec: 0.0,
        samples: 0,
        sum_watts: 0.0,
        peak_watts: 0.0,
        category_kwh: CategoryWatts::default(),
        hours,
        apps: HashMap::new(),
        saved_kwh: None,
        saved_mode_kwh: None,
        saved_app_kwh: None,
        saved_monitor_kwh: None,
        source: None,
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct LegacyHistoryFile {
    days: HashMap<String, DayRecord>,
    app_icons: HashMap<String, String>,
    baseline_profile: Option<BaselineProfileState>,
    backfilled_session_start_ms: Option<i64>,
    task_manager_sync: Option<TaskManagerSyncStatus>,
}

impl Default for LegacyHistoryFile {
    fn default() -> Self {
        Self {
            days: HashMap::new(),
            app_icons: HashMap::new(),
            baseline_profile: None,
            backfilled_session_start_ms: None,
            task_manager_sync: None,
        }
    }
}

pub struct EnergyStore {
    base_dir: PathBuf,
    conn: Connection,
    settings: AppSettings,
    days: BTreeMap<String, DayRecord>,
    app_icons: HashMap<String, String>,
    baseline_profile: BaselineProfileState,
    recent_minutes: Vec<MinutePoint>,
    backfilled_session_start_ms: i64,
    task_manager_sync: Option<TaskManagerSyncStatus>,

    cur_min_key: String,
    cur_min_ts: i64,
    cur_min_sum_w: f64,
    cur_min_samples: u64,
    cur_min_kwh: f64,
    cur_min_cat_sum: CategoryWatts,

    last_tick_ts: i64,
    last_persist_ts: i64,
    dirty_days: HashMap<String, bool>,
    dirty_icons: HashMap<String, bool>,
    dirty_meta: bool,
    sent_icon_keys: HashSet<String>,
}

impl EnergyStore {
    pub fn open(base_dir: &Path) -> Result<Self, String> {
        fs::create_dir_all(base_dir).map_err(|e| format!("mkdir failed: {e}"))?;
        let db_path = base_dir.join("wattpulse.db");
        let conn = Connection::open(&db_path).map_err(|e| format!("sqlite open failed: {e}"))?;

        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA temp_store = MEMORY;
             CREATE TABLE IF NOT EXISTS meta (
                 k TEXT PRIMARY KEY,
                 v TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS days (
                 date TEXT PRIMARY KEY,
                 json TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS app_icons (
                 app_key TEXT PRIMARY KEY,
                 icon_base64 TEXT NOT NULL
             );",
        )
        .map_err(|e| format!("sqlite schema failed: {e}"))?;

        let mut store = Self {
            base_dir: base_dir.to_path_buf(),
            conn,
            settings: AppSettings::default(),
            days: BTreeMap::new(),
            app_icons: HashMap::new(),
            baseline_profile: BaselineProfileState::default(),
            recent_minutes: Vec::new(),
            backfilled_session_start_ms: 0,
            task_manager_sync: None,
            cur_min_key: String::new(),
            cur_min_ts: 0,
            cur_min_sum_w: 0.0,
            cur_min_samples: 0,
            cur_min_kwh: 0.0,
            cur_min_cat_sum: CategoryWatts::default(),
            last_tick_ts: 0,
            last_persist_ts: 0,
            dirty_days: HashMap::new(),
            dirty_icons: HashMap::new(),
            dirty_meta: false,
            sent_icon_keys: HashSet::new(),
        };

        store.load_or_migrate()?;
        Ok(store)
    }

    fn read_meta(&self, key: &str) -> Option<String> {
        self.conn
            .query_row("SELECT v FROM meta WHERE k = ?1", params![key], |row| row.get(0))
            .ok()
    }

    fn write_meta(&self, key: &str, val: &str) {
        let _ = self.conn.execute(
            "INSERT INTO meta (k, v) VALUES (?1, ?2) ON CONFLICT(k) DO UPDATE SET v = excluded.v",
            params![key, val],
        );
    }

    fn load_or_migrate(&mut self) -> Result<(), String> {
        // 1. Load settings from SQLite meta, fallback to legacy settings.json.
        // Upgrade compatibility: existing Personal users (who already had a saved settings row
        // without the new `enterprise` key) keep `personal` mode automatically, while brand-new
        // downloads start in `unset` mode so the 2-branch Onboarding screen appears.
        let mut had_saved_settings = false;
        let mut raw_had_enterprise = false;
        if let Some(raw_s) = self.read_meta("settings") {
            had_saved_settings = true;
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw_s) {
                raw_had_enterprise = val.get("enterprise").is_some();
            }
            if let Ok(parsed) = serde_json::from_str::<AppSettings>(&raw_s) {
                self.settings = parsed;
            }
        } else {
            let legacy_settings = self.base_dir.join("settings.json");
            if legacy_settings.exists() {
                if let Ok(text) = fs::read_to_string(&legacy_settings) {
                    had_saved_settings = true;
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
                        raw_had_enterprise = val.get("enterprise").is_some();
                    }
                    if let Ok(parsed) = serde_json::from_str::<AppSettings>(&text) {
                        self.settings = parsed;
                    }
                }
            }
        }
        if had_saved_settings && !raw_had_enterprise && self.settings.enterprise.app_mode == "unset" {
            self.settings.enterprise.app_mode = "personal".into();
        }
        if !had_saved_settings || !raw_had_enterprise {
            if let Ok(s) = serde_json::to_string(&self.settings) {
                self.write_meta("settings", &s);
            }
        }

        // 2. Load days from SQLite
        let mut stmt = self
            .conn
            .prepare("SELECT date, json FROM days ORDER BY date ASC")
            .map_err(|e| format!("prepare days failed: {e}"))?;
        let rows = stmt
            .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
            .map_err(|e| format!("query days failed: {e}"))?;
        for r in rows.flatten() {
            if let Ok(mut day) = serde_json::from_str::<DayRecord>(&r.1) {
                Self::ensure_24_hours(&mut day);
                self.days.insert(r.0, day);
            }
        }
        drop(stmt);

        // 3. Load app icons from SQLite
        let mut istmt = self
            .conn
            .prepare("SELECT app_key, icon_base64 FROM app_icons")
            .map_err(|e| format!("prepare icons failed: {e}"))?;
        let irows = istmt
            .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
            .map_err(|e| format!("query icons failed: {e}"))?;
        for r in irows.flatten() {
            self.app_icons.insert(r.0, r.1);
        }
        drop(istmt);

        if let Some(bp) = self.read_meta("baseline_profile") {
            if let Ok(parsed) = serde_json::from_str::<BaselineProfileState>(&bp) {
                self.baseline_profile = parsed;
            }
        }
        if let Some(tm) = self.read_meta("task_manager_sync") {
            if let Ok(parsed) = serde_json::from_str::<TaskManagerSyncStatus>(&tm) {
                self.task_manager_sync = Some(parsed);
            }
        }
        if let Some(bs) = self.read_meta("backfilled_session_start_ms") {
            self.backfilled_session_start_ms = bs.parse::<i64>().unwrap_or(0);
        }

        // 4. One-time automatic zero-data-loss migration from legacy Electron history.json!
        let migrated = self.read_meta("migrated_from_history_json").is_some();
        let legacy_history = self.base_dir.join("history.json");
        if !migrated && self.days.is_empty() && legacy_history.exists() {
            if let Ok(text) = fs::read_to_string(&legacy_history) {
                if let Ok(legacy) = serde_json::from_str::<LegacyHistoryFile>(&text) {
                    for (date, mut day) in legacy.days {
                        Self::ensure_24_hours(&mut day);
                        Self::sanitize_day_apps(&mut day);
                        self.dirty_days.insert(date.clone(), true);
                        self.days.insert(date, day);
                    }
                    for (k, b64) in legacy.app_icons {
                        if b64.is_empty() {
                            continue;
                        }
                        if let Some(id) = canonicalize_app_identity(&k, None, None) {
                            if !self.app_icons.contains_key(&id.app_key) {
                                self.dirty_icons.insert(id.app_key.clone(), true);
                                self.app_icons.insert(id.app_key, b64);
                            }
                        }
                    }
                    if let Some(bp) = legacy.baseline_profile {
                        self.baseline_profile = bp;
                    }
                    if let Some(bs) = legacy.backfilled_session_start_ms {
                        self.backfilled_session_start_ms = bs;
                    }
                    if let Some(tm) = legacy.task_manager_sync {
                        self.task_manager_sync = Some(tm);
                    }
                    self.dirty_meta = true;
                    self.flush();
                    self.write_meta("migrated_from_history_json", "1");
                }
            }
        }

        Ok(())
    }

    fn ensure_24_hours(day: &mut DayRecord) {
        if day.hours.len() != 24 {
            let mut fresh = create_empty_day(&day.date);
            for h in &day.hours {
                if h.hour < 24 {
                    fresh.hours[h.hour as usize] = h.clone();
                }
            }
            day.hours = fresh.hours;
        }
        for hb in &mut day.hours {
            if hb.live_sec.is_none() {
                hb.live_sec = Some(if hb.source.as_deref() == Some("windows-eventlog") {
                    0.0
                } else {
                    hb.active_sec
                });
            }
            if hb.backfilled_sec.is_none() {
                hb.backfilled_sec = Some(if hb.source.as_deref() == Some("windows-eventlog") {
                    hb.active_sec
                } else {
                    0.0
                });
            }
        }
    }

    fn sanitize_day_apps(day: &mut DayRecord) {
        let mut clean_map: HashMap<String, AppAccumulated> = HashMap::new();
        for (old_key, acc) in day.apps.drain() {
            let raw_id = if !acc.exe_name.is_empty() {
                acc.exe_name.as_str()
            } else {
                old_key.as_str()
            };
            let Some(id) = canonicalize_app_identity(raw_id, Some(&acc.name), Some(&acc.exe_name)) else {
                continue;
            };
            let merged_cat = merge_detected_category(acc.category.as_deref(), Some(&id.category));
            if let Some(existing) = clean_map.get_mut(&id.app_key) {
                existing.kwh += acc.kwh;
                existing.foreground_sec += acc.foreground_sec;
                existing.background_sec += acc.background_sec;
                existing.cpu_kwh += acc.cpu_kwh;
                existing.gpu_kwh += acc.gpu_kwh;
                existing.sum_watts += acc.sum_watts;
                existing.samples += acc.samples;
                existing.peak_watts = existing.peak_watts.max(acc.peak_watts);
                existing.category = merge_detected_category(existing.category.as_deref(), merged_cat.as_deref());
                if existing.source != acc.source {
                    existing.source = Some("mixed".into());
                }
            } else {
                clean_map.insert(
                    id.app_key.clone(),
                    AppAccumulated {
                        app_key: id.app_key,
                        name: id.name,
                        exe_name: id.exe_name,
                        category: merged_cat,
                        ..acc
                    },
                );
            }
        }
        day.apps = clean_map;

        for hb in &mut day.hours {
            if let Some(old_apps) = hb.apps.take() {
                let mut clean_h: HashMap<String, HourAppAccumulated> = HashMap::new();
                for (old_key, acc) in old_apps {
                    let raw_id = if !acc.exe_name.is_empty() {
                        acc.exe_name.as_str()
                    } else {
                        old_key.as_str()
                    };
                    let Some(id) = canonicalize_app_identity(raw_id, Some(&acc.name), Some(&acc.exe_name)) else {
                        continue;
                    };
                    let merged_cat = merge_detected_category(acc.category.as_deref(), Some(&id.category));
                    if let Some(existing) = clean_h.get_mut(&id.app_key) {
                        existing.kwh += acc.kwh;
                        existing.foreground_sec += acc.foreground_sec;
                        existing.background_sec += acc.background_sec;
                        existing.cpu_kwh += acc.cpu_kwh;
                        existing.gpu_kwh += acc.gpu_kwh;
                        existing.peak_watts = existing.peak_watts.max(acc.peak_watts);
                        existing.category = merge_detected_category(existing.category.as_deref(), merged_cat.as_deref());
                        if existing.source != acc.source {
                            existing.source = Some("mixed".into());
                        }
                    } else {
                        clean_h.insert(
                            id.app_key.clone(),
                            HourAppAccumulated {
                                app_key: id.app_key,
                                name: id.name,
                                exe_name: id.exe_name,
                                category: merged_cat,
                                ..acc
                            },
                        );
                    }
                }
                hb.apps = Some(clean_h);
            }
        }
    }

    pub fn settings(&self) -> &AppSettings {
        &self.settings
    }

    pub fn baseline_profile_mut(&mut self) -> &mut BaselineProfileState {
        self.dirty_meta = true;
        &mut self.baseline_profile
    }

    pub fn automation_inputs_mut(
        &mut self,
    ) -> (&AppSettings, &HashMap<String, String>, &mut BaselineProfileState) {
        self.dirty_meta = true;
        (&self.settings, &self.app_icons, &mut self.baseline_profile)
    }

    pub fn clear_sent_icon_keys(&mut self) {
        self.sent_icon_keys.clear();
    }

    pub fn strip_sent_icons_from_snapshot(&self, snap: &mut LiveSnapshot) {
        if self.sent_icon_keys.is_empty() {
            return;
        }
        for app in &mut snap.apps {
            if self.sent_icon_keys.contains(&app.app_key) {
                app.icon_base64 = None;
            }
        }
        if let Some(ref mut auto) = snap.automation {
            for waste in &mut auto.detected_waste_apps {
                if self.sent_icon_keys.contains(&waste.app_key) {
                    waste.icon_base64 = None;
                }
            }
        }
    }

    pub fn update_settings_from_value(&mut self, mut patch: serde_json::Value) -> AppSettings {
        // Security invariant: generic `update_settings` IPC can NEVER overwrite `enterprise` mode/policy,
        // and cannot tamper with company-managed electricity pricing while locked in Employee mode.
        if let Some(obj) = patch.as_object_mut() {
            obj.remove("enterprise");
            if self.settings.enterprise.app_mode == "enterprise_employee"
                && self.settings.enterprise.policy.lock_employee_settings
            {
                obj.remove("tariffMode");
                obj.remove("fixedRateVnd");
                obj.remove("vatPercent");
                obj.remove("billingStartDay");
            }
        }

        if let Ok(mut cur_val) = serde_json::to_value(&self.settings) {
            merge_json(&mut cur_val, patch);
            if let Ok(updated) = serde_json::from_value::<AppSettings>(cur_val) {
                self.settings = updated;
            }
        }
        if let Ok(s) = serde_json::to_string(&self.settings) {
            self.write_meta("settings", &s);
        }
        self.settings.clone()
    }

    pub fn enterprise_device_token(&self) -> Option<String> {
        self.read_meta("enterprise_device_token")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }

    pub fn set_enterprise_device_token(&self, token: &str) {
        self.write_meta("enterprise_device_token", token.trim());
    }

    pub fn clear_enterprise_device_token(&self) {
        let _ = self
            .conn
            .execute("DELETE FROM meta WHERE k = 'enterprise_device_token'", []);
    }

    pub fn save_settings(&self) {
        if let Ok(s) = serde_json::to_string(&self.settings) {
            self.write_meta("settings", &s);
        }
    }

    pub fn settings_mut(&mut self) -> &mut AppSettings {
        &mut self.settings
    }

    pub fn record_tick(
        &mut self,
        raw: &RawSensorTick,
        smart_plug_opt: Option<SmartPlugLiveStatus>,
    ) -> LiveSnapshot {
        let now_ms = if raw.ts > 0 { raw.ts } else { Local::now().timestamp_millis() };
        let dt_sec = if self.last_tick_ts > 0 {
            ((now_ms - self.last_tick_ts) as f64 / 1000.0).clamp(0.2, 5.0)
        } else {
            1.0
        };
        self.last_tick_ts = now_ms;

        // 1. Apply component overrides & custom accessories
        let mut adjusted_components: Vec<HardwareComponent> = Vec::with_capacity(raw.components.len() + 6);
        let mut dc_internal_w = 0.0_f64;
        let mut display_w = 0.0_f64;
        let mut external_display_ac_w = 0.0_f64;
        let mut peripheral_w = 0.0_f64;
        let mut cat_w = CategoryWatts::default();

        for c in &raw.components {
            let ov = self.settings.component_overrides.get(&c.id);
            let enabled = ov.and_then(|o| o.enabled).unwrap_or(true);
            let w = if !enabled {
                0.0
            } else if let Some(ov_w) = ov.and_then(|o| o.watts) {
                ov_w.max(0.0)
            } else {
                c.watts.max(0.0)
            };

            let mut item = c.clone();
            item.base_watts = Some(c.watts);
            item.watts = (w * 100.0).round() / 100.0;
            item.override_watts = ov.and_then(|o| o.watts);
            item.enabled = Some(enabled);
            if ov.and_then(|o| o.watts).is_some() {
                item.source = "custom".into();
            }

            if enabled {
                match item.category.as_str() {
                    "display" => {
                        display_w += w;
                        cat_w.display += w;
                        let conn_low = item.connection_type.to_lowercase();
                        if conn_low.contains("internal")
                            || conn_low.contains("edp")
                            || conn_low.contains("built-in")
                            || conn_low.contains("laptop")
                        {
                            // Built-in laptop panels run off the laptop DC rail, not a separate AC plug.
                            dc_internal_w += w;
                        } else {
                            external_display_ac_w += w;
                        }
                    }
                    "peripheral" => {
                        peripheral_w += w;
                        cat_w.peripheral += w;
                        // USB-powered peripherals draw from PC PSU DC rail
                        if item.connection_type.contains("USB") {
                            dc_internal_w += w;
                        }
                    }
                    "compute" => {
                        dc_internal_w += w;
                        cat_w.compute += w;
                    }
                    _ => {
                        dc_internal_w += w;
                        cat_w.system += w;
                    }
                }
            }
            adjusted_components.push(item);
        }

        // Custom desk accessories on same AC power strip
        // Custom displays already contribute to display_w in the wall estimate.
        let mut other_ac_w = 0.0_f64;
        for acc in &self.settings.custom_accessories {
            let w = if acc.enabled { acc.watts.max(0.0) } else { 0.0 };
            if acc.category != "display" {
                other_ac_w += w;
            }
            if acc.enabled {
                match acc.category.as_str() {
                    "display" => {
                        display_w += w;
                        external_display_ac_w += w;
                        cat_w.display += w;
                    }
                    "peripheral" => {
                        peripheral_w += w;
                        cat_w.peripheral += w;
                    }
                    _ => cat_w.system += w,
                }
            }
            adjusted_components.push(HardwareComponent {
                id: acc.id.clone(),
                name: acc.name.clone(),
                category: acc.category.clone(),
                sub_type: acc.sub_type.clone(),
                connection_type: "Ổ điện chung AC".into(),
                watts: w,
                base_watts: Some(acc.watts),
                max_watts: acc.watts,
                source: "custom".into(),
                status: if acc.enabled { "active".into() } else { "standby".into() },
                details: acc.details.clone(),
                vid_pid: None,
                battery_pct: None,
                override_watts: None,
                enabled: Some(acc.enabled),
            });
        }

        // 2. Desktop 80+ PSU efficiency curve OR Laptop Battery/USB-C PD power model
        let laptop_batt = raw.battery.as_ref().filter(|b| b.present);
        let (eff, pc_ac_w, psu_loss_w) = if let Some(batt) = laptop_batt {
            if let Some(sys_in) = batt.system_input_watts.filter(|&w| w > 0.5) {
                let e = 0.91;
                dc_internal_w = sys_in;
                let ac = sys_in / e;
                let loss = (ac - sys_in).max(0.0);
                cat_w.system += loss;
                adjusted_components.push(HardwareComponent {
                    id: "psu-loss".into(),
                    name: "Hao hụt bộ sạc Laptop (hiệu suất 91%)".into(),
                    category: "system".into(),
                    sub_type: "psu".into(),
                    connection_type: "USB-C PD / Adapter".into(),
                    watts: (loss * 10.0).round() / 10.0,
                    base_watts: Some(loss),
                    max_watts: 25.0,
                    source: "sensor".into(),
                    status: "active".into(),
                    details: format!("Cảm biến nguồn vào hệ thống {:.1} W (hiệu suất adapter ~91%)", sys_in),
                    vid_pid: None,
                    battery_pct: batt.percent,
                    override_watts: None,
                    enabled: Some(true),
                });
                (e, ac, loss)
            } else if !batt.ac_online {
                let measured_dc = batt.discharge_watts.filter(|&w| w > 0.5);
                if let Some(dis_w) = measured_dc {
                    dc_internal_w = dis_w;
                }
                let e = 0.86;
                let ac = dc_internal_w / e;
                let loss = (ac - dc_internal_w).max(0.0);
                cat_w.system += loss;
                adjusted_components.push(HardwareComponent {
                    id: "psu-loss".into(),
                    name: "Hao hụt nạp/xả pin Laptop (hiệu suất 86%)".into(),
                    category: "system".into(),
                    sub_type: "psu".into(),
                    connection_type: "Pin Laptop".into(),
                    watts: (loss * 10.0).round() / 10.0,
                    base_watts: Some(loss),
                    max_watts: 25.0,
                    source: if measured_dc.is_some() { "sensor".into() } else { "estimated".into() },
                    status: "active".into(),
                    details: format!(
                        "Đang dùng pin{} · công suất xả {:.1} W (quy đổi điện nạp lại ~86%)",
                        batt.percent.map(|p| format!(" ({p}%)")).unwrap_or_default(),
                        dc_internal_w
                    ),
                    vid_pid: None,
                    battery_pct: batt.percent,
                    override_watts: None,
                    enabled: Some(true),
                });
                (e, ac, loss)
            } else {
                if let Some(chg_w) = batt.charge_watts.filter(|&w| w > 1.0 && batt.charging) {
                    dc_internal_w += chg_w;
                    cat_w.system += chg_w;
                    adjusted_components.push(HardwareComponent {
                        id: "battery-charge".into(),
                        name: "Đang sạc pin Laptop".into(),
                        category: "system".into(),
                        sub_type: "psu".into(),
                        connection_type: "Pin nội bộ".into(),
                        watts: (chg_w * 10.0).round() / 10.0,
                        base_watts: Some(chg_w),
                        max_watts: 100.0,
                        source: "sensor".into(),
                        status: "active".into(),
                        details: format!(
                            "Đang nạp pin{} (+{:.1} W)",
                            batt.percent.map(|p| format!(" ({p}%)")).unwrap_or_default(),
                            chg_w
                        ),
                        vid_pid: None,
                        battery_pct: batt.percent,
                        override_watts: None,
                        enabled: Some(true),
                    });
                }
                let e = 0.90;
                let ac = dc_internal_w / e;
                let loss = (ac - dc_internal_w).max(0.0);
                cat_w.system += loss;
                adjusted_components.push(HardwareComponent {
                    id: "psu-loss".into(),
                    name: "Hao hụt bộ sạc Laptop (hiệu suất 90%)".into(),
                    category: "system".into(),
                    sub_type: "psu".into(),
                    connection_type: "AC → DC (Adapter)".into(),
                    watts: (loss * 10.0).round() / 10.0,
                    base_watts: Some(loss),
                    max_watts: 25.0,
                    source: "estimated".into(),
                    status: "active".into(),
                    details: format!(
                        "Đang cắm sạc{} · tải DC {:.1} W (hiệu suất adapter ~90%)",
                        batt.percent.map(|p| format!(" · Pin {p}%")).unwrap_or_default(),
                        dc_internal_w
                    ),
                    vid_pid: None,
                    battery_pct: batt.percent,
                    override_watts: None,
                    enabled: Some(true),
                });
                (e, ac, loss)
            }
        } else {
            let eff = compute_psu_efficiency_at_load(
                self.settings.psu_efficiency,
                dc_internal_w,
                self.settings.psu_rated_watts,
            );
            let pc_ac_w = if eff > 0.1 { dc_internal_w / eff } else { dc_internal_w };
            let psu_loss_w = (pc_ac_w - dc_internal_w).max(0.0);
            cat_w.system += psu_loss_w;

            adjusted_components.push(HardwareComponent {
                id: "psu-loss".into(),
                name: format!(
                    "Hao hụt bộ nguồn (hiệu suất {}% · {} W)",
                    (eff * 100.0).round() as i32,
                    self.settings.psu_rated_watts.round() as i32
                ),
                category: "system".into(),
                sub_type: "psu".into(),
                connection_type: "AC → DC".into(),
                watts: (psu_loss_w * 10.0).round() / 10.0,
                base_watts: Some(psu_loss_w),
                max_watts: 90.0,
                source: "estimated".into(),
                status: "active".into(),
                details: format!(
                    "Đường cong hiệu suất 80+ (đỉnh {}%, tải DC {:.1}W / {}W)",
                    (self.settings.psu_efficiency * 100.0).round() as i32,
                    dc_internal_w,
                    self.settings.psu_rated_watts.round() as i32
                ),
                vid_pid: None,
                battery_pct: None,
                override_watts: None,
                enabled: Some(true),
            });
            (eff, pc_ac_w, psu_loss_w)
        };

        let estimated_wall_w = pc_ac_w + external_display_ac_w + other_ac_w;
        let mut wall_w = estimated_wall_w;
        let mut final_smart_plug = smart_plug_opt;

        // 3. Optional Smart Plug LAN true AC wall override (Shelly / Tapo / Tasmota / HA)
        if let Some(ref mut sp) = final_smart_plug {
            if sp.enabled && sp.connected {
                if let Some(plug_w) = sp.wall_watts {
                    if plug_w > 5.0 {
                        let residual = plug_w - estimated_wall_w;
                        sp.residual_watts = Some((residual * 10.0).round() / 10.0);
                        wall_w = plug_w;
                        if residual > 1.0 {
                            cat_w.system += residual;
                            adjusted_components.push(HardwareComponent {
                                id: "smart-plug-residual".into(),
                                name: format!("Phần chênh đo ổ cắm ({})", sp.provider_label),
                                category: "system".into(),
                                sub_type: "psu".into(),
                                connection_type: "Ổ cắm thông minh AC".into(),
                                watts: (residual * 10.0).round() / 10.0,
                                base_watts: Some(residual),
                                max_watts: 300.0,
                                source: "sensor".into(),
                                status: "active".into(),
                                details: "Sai khác thực tế giữa công tơ ổ cắm LAN và cảm biến nội bộ (đèn, loa, độ sáng màn hình...)".into(),
                                vid_pid: None,
                                battery_pct: None,
                                override_watts: None,
                                enabled: Some(true),
                            });
                        }
                    }
                }
            }
        }

        // 4. Canonicalize & sanitize live apps + store newly captured icons
        let mut canonical_apps: HashMap<String, AppLiveMetric> = HashMap::new();
        for a in &raw.apps {
            let raw_id = if !a.exe_path.is_empty() {
                a.exe_path.as_str()
            } else if !a.exe_name.is_empty() {
                a.exe_name.as_str()
            } else {
                a.app_key.as_str()
            };
            let Some(id) = canonicalize_app_identity(raw_id, Some(&a.name), Some(&a.exe_name)) else {
                continue;
            };
            if let Some(ref icon) = a.icon_base64 {
                if !icon.is_empty() && !self.app_icons.contains_key(&id.app_key) {
                    self.app_icons.insert(id.app_key.clone(), icon.clone());
                    self.dirty_icons.insert(id.app_key.clone(), true);
                }
            }
            let icon_ref = if self.sent_icon_keys.contains(&id.app_key) {
                None
            } else {
                self.app_icons.get(&id.app_key).cloned().or_else(|| a.icon_base64.clone())
            };
            let resolved_cat = merge_detected_category(Some(&id.category), a.category.as_deref());
            if let Some(prev) = canonical_apps.get_mut(&id.app_key) {
                prev.watts += a.watts;
                prev.cpu_watts += a.cpu_watts;
                prev.gpu_watts += a.gpu_watts;
                prev.cpu_pct += a.cpu_pct;
                prev.gpu_pct = (prev.gpu_pct + a.gpu_pct).min(100.0);
                prev.ram_mb += a.ram_mb;
                prev.category = merge_detected_category(prev.category.as_deref(), resolved_cat.as_deref());
                if a.is_foreground {
                    prev.is_foreground = true;
                    if !a.window_title.is_empty() {
                        prev.window_title = a.window_title.clone();
                    }
                }
            } else {
                canonical_apps.insert(
                    id.app_key.clone(),
                    AppLiveMetric {
                        app_key: id.app_key,
                        name: id.name,
                        exe_name: id.exe_name,
                        exe_path: a.exe_path.clone(),
                        watts: a.watts,
                        cpu_watts: a.cpu_watts,
                        gpu_watts: a.gpu_watts,
                        cpu_pct: a.cpu_pct,
                        gpu_pct: a.gpu_pct,
                        ram_mb: a.ram_mb,
                        is_foreground: a.is_foreground,
                        window_title: a.window_title.clone(),
                        category: resolved_cat,
                        icon_base64: icon_ref,
                    },
                );
            }
        }
        let mut live_apps: Vec<AppLiveMetric> = canonical_apps.into_values().collect();
        live_apps.sort_by(|a, b| b.watts.partial_cmp(&a.watts).unwrap_or(std::cmp::Ordering::Equal));

        let fg_app_key = live_apps
            .iter()
            .find(|a| a.is_foreground)
            .map(|a| a.app_key.clone())
            .unwrap_or_else(|| {
                canonicalize_app_identity(&raw.foreground_app_key, None, None)
                    .map(|c| c.app_key)
                    .unwrap_or_default()
            });

        // 5. Integrate energy into DayRecord & HourBucket
        let dt_local: DateTime<Local> = Local
            .timestamp_millis_opt(now_ms)
            .single()
            .unwrap_or_else(Local::now);
        let today_key = dt_local.format("%Y-%m-%d").to_string();
        let hour = dt_local.hour().min(23) as usize;
        let add_kwh = (wall_w * dt_sec) / 3_600_000.0;
        let cat_sum = (cat_w.compute + cat_w.display + cat_w.peripheral + cat_w.system).max(0.1);
        let add_cat = CategoryWatts {
            compute: add_kwh * (cat_w.compute / cat_sum),
            display: add_kwh * (cat_w.display / cat_sum),
            peripheral: add_kwh * (cat_w.peripheral / cat_sum),
            system: add_kwh * (cat_w.system / cat_sum),
        };

        let day = self
            .days
            .entry(today_key.clone())
            .or_insert_with(|| create_empty_day(&today_key));
        day.kwh += add_kwh;
        day.total_tracked_sec += dt_sec;
        day.active_sec += dt_sec;
        day.samples += 1;
        day.sum_watts += wall_w;
        if wall_w > day.peak_watts {
            day.peak_watts = (wall_w * 10.0).round() / 10.0;
        }
        day.category_kwh.compute += add_cat.compute;
        day.category_kwh.display += add_cat.display;
        day.category_kwh.peripheral += add_cat.peripheral;
        day.category_kwh.system += add_cat.system;
        day.source = Some(match day.source.as_deref() {
            Some("windows-eventlog") | Some("srum-taskmgr") | Some("mixed") => "mixed".into(),
            _ => "live".into(),
        });

        let hb = &mut day.hours[hour];
        hb.kwh += add_kwh;
        hb.active_sec = (hb.active_sec + dt_sec).min(3600.0);
        hb.live_sec = Some((hb.live_sec.unwrap_or(0.0) + dt_sec).min(3600.0));
        hb.samples += 1;
        hb.sum_watts += wall_w;
        if wall_w > hb.peak_watts {
            hb.peak_watts = (wall_w * 10.0).round() / 10.0;
        }
        hb.category_kwh.compute += add_cat.compute;
        hb.category_kwh.display += add_cat.display;
        hb.category_kwh.peripheral += add_cat.peripheral;
        hb.category_kwh.system += add_cat.system;
        hb.source = Some(match hb.source.as_deref() {
            Some("windows-eventlog") | Some("srum-taskmgr") | Some("mixed") => "mixed".into(),
            _ => "live".into(),
        });

        let hb_apps = hb.apps.get_or_insert_with(HashMap::new);
        for app in &live_apps {
            let app_kwh = (app.watts * dt_sec) / 3_600_000.0;
            let cpu_kwh = (app.cpu_watts * dt_sec) / 3_600_000.0;
            let gpu_kwh = (app.gpu_watts * dt_sec) / 3_600_000.0;

            let d_acc = day.apps.entry(app.app_key.clone()).or_insert_with(|| AppAccumulated {
                app_key: app.app_key.clone(),
                name: app.name.clone(),
                exe_name: app.exe_name.clone(),
                kwh: 0.0,
                foreground_sec: 0.0,
                background_sec: 0.0,
                peak_watts: 0.0,
                sum_watts: 0.0,
                samples: 0,
                cpu_kwh: 0.0,
                gpu_kwh: 0.0,
                category: app.category.clone(),
                source: Some("live".into()),
            });
            d_acc.kwh += app_kwh;
            d_acc.cpu_kwh += cpu_kwh;
            d_acc.gpu_kwh += gpu_kwh;
            d_acc.category = merge_detected_category(d_acc.category.as_deref(), app.category.as_deref());
            if !app.name.is_empty()
                && d_acc.name.eq_ignore_ascii_case(&d_acc.app_key)
                && !app.name.eq_ignore_ascii_case(&d_acc.app_key)
            {
                d_acc.name = app.name.clone();
            }
            if app.is_foreground {
                d_acc.foreground_sec += dt_sec;
            } else {
                d_acc.background_sec += dt_sec;
            }
            d_acc.sum_watts += app.watts;
            d_acc.samples += 1;
            if app.watts > d_acc.peak_watts {
                d_acc.peak_watts = (app.watts * 10.0).round() / 10.0;
            }
            if d_acc.source.as_deref() != Some("live") {
                d_acc.source = Some("mixed".into());
            }

            let h_acc = hb_apps.entry(app.app_key.clone()).or_insert_with(|| HourAppAccumulated {
                app_key: app.app_key.clone(),
                name: app.name.clone(),
                exe_name: app.exe_name.clone(),
                kwh: 0.0,
                foreground_sec: 0.0,
                background_sec: 0.0,
                peak_watts: 0.0,
                cpu_kwh: 0.0,
                gpu_kwh: 0.0,
                category: app.category.clone(),
                source: Some("live".into()),
            });
            h_acc.kwh += app_kwh;
            h_acc.cpu_kwh += cpu_kwh;
            h_acc.gpu_kwh += gpu_kwh;
            h_acc.category = merge_detected_category(h_acc.category.as_deref(), app.category.as_deref());
            if app.is_foreground {
                h_acc.foreground_sec += dt_sec;
            } else {
                h_acc.background_sec += dt_sec;
            }
            if app.watts > h_acc.peak_watts {
                h_acc.peak_watts = (app.watts * 10.0).round() / 10.0;
            }
            if h_acc.source.as_deref() != Some("live") {
                h_acc.source = Some("mixed".into());
            }
        }

        self.dirty_days.insert(today_key.clone(), true);

        // 6. Update rolling 60-minute series
        let min_key = dt_local.format("%Y-%m-%d %H:%M").to_string();
        if self.cur_min_key != min_key {
            if self.cur_min_samples > 0 {
                let s = self.cur_min_samples as f64;
                self.recent_minutes.push(MinutePoint {
                    ts: self.cur_min_ts,
                    label: Local
                        .timestamp_millis_opt(self.cur_min_ts)
                        .single()
                        .unwrap_or(dt_local)
                        .format("%H:%M")
                        .to_string(),
                    watts: ((self.cur_min_sum_w / s) * 10.0).round() / 10.0,
                    kwh: self.cur_min_kwh,
                    category_watts: CategoryWatts {
                        compute: self.cur_min_cat_sum.compute / s,
                        display: self.cur_min_cat_sum.display / s,
                        peripheral: self.cur_min_cat_sum.peripheral / s,
                        system: self.cur_min_cat_sum.system / s,
                    },
                });
                if self.recent_minutes.len() > 60 {
                    self.recent_minutes.remove(0);
                }
            }
            self.cur_min_key = min_key;
            self.cur_min_ts = now_ms;
            self.cur_min_sum_w = 0.0;
            self.cur_min_samples = 0;
            self.cur_min_kwh = 0.0;
            self.cur_min_cat_sum = CategoryWatts::default();
        }
        self.cur_min_sum_w += wall_w;
        self.cur_min_samples += 1;
        self.cur_min_kwh += add_kwh;
        self.cur_min_cat_sum.compute += cat_w.compute;
        self.cur_min_cat_sum.display += cat_w.display;
        self.cur_min_cat_sum.peripheral += cat_w.peripheral;
        self.cur_min_cat_sum.system += cat_w.system;

        // 7. Compute Today + Current Billing Cycle (Day 1..end) cost
        let cycle = get_current_billing_cycle(self.settings.billing_start_day);
        let mut month_kwh = 0.0_f64;
        let mut month_active_sec = 0.0_f64;
        for (dk, rec) in &self.days {
            if dk >= &cycle.start_date_key && dk <= &cycle.end_date_key {
                month_kwh += rec.kwh;
                month_active_sec += rec.active_sec;
            }
        }
        let month_bill = calculate_pc_electricity_cost(month_kwh, &self.settings);
        let marginal_rate = get_marginal_rate_vnd_per_kwh(month_kwh, &self.settings);
        let eff_rate = if month_kwh > 0.01 {
            month_bill.effective_rate_vnd_per_kwh
        } else {
            marginal_rate
        };

        let today_rec = self.days.get(&today_key).unwrap();
        let today_kwh = today_rec.kwh;
        let today_active_sec = today_rec.active_sec;
        let today_cost_vnd = kwh_to_vnd(today_kwh, eff_rate);

        // Flush to SQLite WAL every 15s
        if now_ms - self.last_persist_ts >= 15_000 {
            self.flush();
            self.last_persist_ts = now_ms;
        }

        let r1 = |v: f64| (v * 10.0).round() / 10.0;
        LiveSnapshot {
            ts: now_ms,
            wall_watts: r1(wall_w),
            dc_internal_watts: r1(dc_internal_w),
            psu_loss_watts: r1(psu_loss_w),
            psu_efficiency: (eff * 1000.0).round() / 1000.0,
            display_watts: r1(display_w),
            peripheral_watts: r1(peripheral_w),
            category_watts: CategoryWatts {
                compute: r1(cat_w.compute),
                display: r1(cat_w.display),
                peripheral: r1(cat_w.peripheral),
                system: r1(cat_w.system),
            },
            cpu_watts: r1(raw.cpu_watts),
            cpu_sensor_real: raw.cpu_sensor_real,
            cpu_util_pct: r1(raw.cpu_util_pct),
            cpu_temp_c: r1(raw.cpu_temp_c),
            gpu_watts: r1(raw.gpu_watts),
            gpu_sensor_real: raw.gpu_sensor_real,
            gpu_util_pct: r1(raw.gpu_util_pct),
            gpu_temp_c: r1(raw.gpu_temp_c),
            ram_used_gb: r1(raw.ram_used_gb),
            ram_total_gb: r1(raw.ram_total_gb),
            disk_pct: r1(raw.disk_pct),
            user_active: raw.user_active,
            foreground_app_key: fg_app_key,
            foreground_title: raw.foreground_title.clone(),
            components: adjusted_components,
            apps: live_apps,
            today_kwh,
            today_cost_vnd,
            today_active_sec,
            month_kwh,
            month_cost_vnd: month_bill.total_vnd,
            month_active_sec,
            billing_cycle_label: format!("{} ({})", cycle.short_label, cycle.range_label),
            current_rate_vnd_per_kwh: eff_rate,
            savings: None,
            automation: None,
            budget: None,
            smart_plug: final_smart_plug,
            battery: raw.battery.clone(),
        }
    }

    pub fn record_savings_tick(
        &mut self,
        eval_res: &TickSavingsEvaluation,
        dt_sec: f64,
        now_ms: i64,
        calibrating: bool,
        calibration_step_label: Option<String>,
    ) -> LiveSavingsSummary {
        let today_key = local_date_key(now_ms);
        let day = self
            .days
            .entry(today_key.clone())
            .or_insert_with(|| create_empty_day(&today_key));

        if self.baseline_profile.setup_started_date_key.is_none() && eval_res.saved_watts_total > 0.5 {
            self.baseline_profile.setup_started_date_key = Some(today_key.clone());
            self.dirty_meta = true;
        }

        let add_total = (eval_res.saved_watts_total.max(0.0) * dt_sec) / 3_600_000.0;
        let add_mode = (eval_res.mode_and_hz_watts.max(0.0) * dt_sec) / 3_600_000.0;
        let add_app = (eval_res.app_mitigation_watts.max(0.0) * dt_sec) / 3_600_000.0;
        let add_mon = (eval_res.monitor_off_watts.max(0.0) * dt_sec) / 3_600_000.0;

        if add_total > 0.0 {
            day.saved_kwh = Some(day.saved_kwh.unwrap_or(0.0) + add_total);
            day.saved_mode_kwh = Some(day.saved_mode_kwh.unwrap_or(0.0) + add_mode);
            day.saved_app_kwh = Some(day.saved_app_kwh.unwrap_or(0.0) + add_app);
            day.saved_monitor_kwh = Some(day.saved_monitor_kwh.unwrap_or(0.0) + add_mon);
            self.dirty_days.insert(today_key.clone(), true);
        }

        let cycle = get_current_billing_cycle(self.settings.billing_start_day);
        let mut month_actual_kwh = 0.0_f64;
        let mut month_saved_kwh = 0.0_f64;
        for (k, rec) in &self.days {
            if k >= &cycle.start_date_key && k <= &cycle.end_date_key {
                month_actual_kwh += rec.kwh;
                month_saved_kwh += rec.saved_kwh.unwrap_or(0.0);
            }
        }

        let month_actual_bill = calculate_pc_electricity_cost(month_actual_kwh, &self.settings);
        let month_baseline_kwh = month_actual_kwh + month_saved_kwh;
        let month_baseline_bill = calculate_pc_electricity_cost(month_baseline_kwh, &self.settings);
        let month_saved_vnd = (month_baseline_bill.total_vnd - month_actual_bill.total_vnd).max(0.0);

        let today_rec = self.days.get(&today_key).unwrap();
        let today_saved_kwh = today_rec.saved_kwh.unwrap_or(0.0);
        let today_baseline_kwh = today_rec.kwh + today_saved_kwh;
        let marginal_rate = if month_saved_kwh > 0.0005 {
            month_saved_vnd / month_saved_kwh
        } else {
            get_marginal_rate_vnd_per_kwh(month_actual_kwh, &self.settings)
        };
        let today_actual_rate = if month_actual_kwh > 0.001 {
            month_actual_bill.effective_rate_vnd_per_kwh
        } else {
            marginal_rate
        };
        let today_saved_vnd = kwh_to_vnd(today_saved_kwh, marginal_rate);
        let today_actual_vnd = kwh_to_vnd(today_rec.kwh, today_actual_rate);
        let today_baseline_vnd = today_actual_vnd + today_saved_vnd;
        let month_saved_pct = if month_baseline_kwh > 0.001 {
            ((month_saved_kwh / month_baseline_kwh) * 1000.0).round() / 10.0
        } else {
            0.0
        };
        let calibrated_bucket_count = self
            .baseline_profile
            .buckets
            .values()
            .filter(|b| b.samples >= 6)
            .count();

        LiveSavingsSummary {
            saved_watts_now: eval_res.saved_watts_total,
            baseline_wall_watts_now: eval_res.baseline_wall_watts,
            mode_and_hz_watts_now: eval_res.mode_and_hz_watts,
            app_mitigation_watts_now: eval_res.app_mitigation_watts,
            monitor_off_watts_now: eval_res.monitor_off_watts,
            current_bucket_id: eval_res.bucket_id.clone(),
            current_bucket_label: eval_res.bucket_label.clone(),
            calibration_source: eval_res.calibration_source.clone(),
            calibrated_bucket_count,
            today_saved_kwh,
            today_saved_vnd,
            today_baseline_kwh,
            today_baseline_vnd,
            today_saved_mode_kwh: today_rec.saved_mode_kwh.unwrap_or(0.0),
            today_saved_app_kwh: today_rec.saved_app_kwh.unwrap_or(0.0),
            today_saved_monitor_kwh: today_rec.saved_monitor_kwh.unwrap_or(0.0),
            month_saved_kwh,
            month_saved_vnd,
            month_baseline_kwh,
            month_baseline_vnd: month_baseline_bill.total_vnd,
            month_saved_pct,
            calibrating: Some(calibrating),
            calibration_step_label,
        }
    }

    pub fn apply_windows_backfill(
        &mut self,
        payload: &WindowsBackfillPayload,
        wall_watts: f64,
        cat_watts: &CategoryWatts,
    ) -> TaskManagerSyncStatus {
        let wall_w = wall_watts.max(45.0);
        let cat_sum = cat_watts.compute + cat_watts.display + cat_watts.peripheral + cat_watts.system;
        let ratios = if cat_sum > 1.0 {
            CategoryWatts {
                compute: cat_watts.compute / cat_sum,
                display: cat_watts.display / cat_sum,
                peripheral: cat_watts.peripheral / cat_sum,
                system: cat_watts.system / cat_sum,
            }
        } else {
            CategoryWatts {
                compute: 0.37,
                display: 0.35,
                peripheral: 0.05,
                system: 0.23,
            }
        };

        for (k, icon) in &payload.app_icons {
            if icon.is_empty() {
                continue;
            }
            if let Some(id) = canonicalize_app_identity(k, None, None) {
                if !self.app_icons.contains_key(&id.app_key) {
                    self.app_icons.insert(id.app_key.clone(), icon.clone());
                    self.dirty_icons.insert(id.app_key, true);
                }
            }
        }

        let mut days_imported = 0usize;
        for src_day in &payload.days {
            if src_day.date.is_empty() || src_day.hour_active_sec.len() != 24 {
                continue;
            }
            let day = self
                .days
                .entry(src_day.date.clone())
                .or_insert_with(|| create_empty_day(&src_day.date));
            let mut touched = false;

            for h in 0..24 {
                let event_sec = src_day.hour_active_sec[h].clamp(0.0, 3600.0);
                if event_sec <= 0.0 {
                    continue;
                }
                let hb = &mut day.hours[h];
                let live_sec = hb.live_sec.unwrap_or(0.0);
                let prev_bf = hb.backfilled_sec.unwrap_or(0.0);
                let desired_bf = (event_sec - live_sec).max(0.0);
                let delta_sec = desired_bf - prev_bf;

                if delta_sec > 10.0 {
                    let hour_factor = if h >= 20 || h <= 1 {
                        1.08
                    } else if (13..=18).contains(&h) {
                        1.0
                    } else {
                        0.92
                    };
                    let est_w = wall_w * hour_factor;
                    let add_kwh = (est_w * delta_sec) / 3_600_000.0;
                    let add_samples = delta_sec.round().max(1.0) as u64;

                    hb.kwh += add_kwh;
                    hb.active_sec = (live_sec + desired_bf).min(3600.0);
                    hb.backfilled_sec = Some(desired_bf);
                    hb.samples += add_samples;
                    hb.sum_watts += est_w * add_samples as f64;
                    hb.peak_watts = hb.peak_watts.max((est_w * 1.15 * 10.0).round() / 10.0);
                    hb.category_kwh.compute += add_kwh * ratios.compute;
                    hb.category_kwh.display += add_kwh * ratios.display;
                    hb.category_kwh.peripheral += add_kwh * ratios.peripheral;
                    hb.category_kwh.system += add_kwh * ratios.system;
                    hb.source = Some(if live_sec > 10.0 {
                        "mixed".into()
                    } else {
                        "windows-eventlog".into()
                    });
                    touched = true;
                }
            }

            if touched {
                Self::recompute_day_totals(day);
                self.dirty_days.insert(src_day.date.clone(), true);
                days_imported += 1;
            }
        }

        let today_key = local_date_key(payload.generated_at);
        let apps_count = self
            .days
            .get(&today_key)
            .map(|d| d.apps.len())
            .unwrap_or(0);

        let status = TaskManagerSyncStatus {
            last_sync_ts: Local::now().timestamp_millis(),
            mode: if self.task_manager_sync.as_ref().map(|s| s.mode.as_str()) == Some("srum") {
                "srum".into()
            } else {
                "quick".into()
            },
            sessions_imported: payload.session_count,
            days_imported: days_imported.max(payload.days.len()),
            apps_imported: apps_count,
            message: format!(
                "Đã đồng bộ {} ngày ({} phiên bật máy) từ Windows Event Log & Task Manager",
                payload.days.len(),
                payload.session_count
            ),
        };
        self.task_manager_sync = Some(status.clone());
        self.dirty_meta = true;
        self.flush();
        status
    }

    pub fn apply_srum_records(&mut self, parsed: &SrumParseResult, wall_watts: f64) -> TaskManagerSyncStatus {
        let mut by_day: HashMap<String, HashMap<String, (String, String, f64, f64, f64, u32, u32, Option<String>)>> =
            HashMap::new();
        let mut by_day_hour: HashMap<(String, u32), HashMap<String, (String, String, f64, f64, f64, u32, u32, Option<String>)>> =
            HashMap::new();

        for r in &parsed.records {
            let entry = by_day
                .entry(r.date.clone())
                .or_default()
                .entry(r.app_key.clone())
                .or_insert_with(|| (r.name.clone(), r.exe_name.clone(), 0.0, 0.0, 0.0, 0, 0, r.category.clone()));
            entry.2 += r.energy_kwh;
            entry.3 += r.cpu_energy_kwh;
            entry.4 += r.active_sec;
            if r.is_foreground {
                entry.5 += 1;
            }
            entry.6 += 1;
            entry.7 = merge_detected_category(entry.7.as_deref(), r.category.as_deref());

            if r.hour < 24 {
                let he = by_day_hour
                    .entry((r.date.clone(), r.hour))
                    .or_default()
                    .entry(r.app_key.clone())
                    .or_insert_with(|| (r.name.clone(), r.exe_name.clone(), 0.0, 0.0, 0.0, 0, 0, r.category.clone()));
                he.2 += r.energy_kwh;
                he.3 += r.cpu_energy_kwh;
                he.4 += r.active_sec;
                if r.is_foreground {
                    he.5 += 1;
                }
                he.6 += 1;
                he.7 = merge_detected_category(he.7.as_deref(), r.category.as_deref());
            }
        }

        let today_key = local_date_key(Local::now().timestamp_millis());
        let mut days_touched = 0usize;
        let mut total_apps = 0usize;

        for (date_key, apps_map) in &by_day {
            let day = self
                .days
                .entry(date_key.clone())
                .or_insert_with(|| create_empty_day(date_key));

            let day_compute_pool = if day.category_kwh.compute > 0.005 {
                day.category_kwh.compute
            } else {
                ((wall_watts.max(45.0) * 0.4 * day.active_sec.max(3600.0)) / 3_600_000.0).max(0.05)
            };

            let sum_weight: f64 = apps_map
                .values()
                .map(|a| {
                    if parsed.has_energy_mj && a.2 > 0.0 {
                        a.2
                    } else {
                        a.4 + a.6 as f64 * 30.0
                    }
                })
                .sum::<f64>()
                .max(1.0);

            for (app_key, info) in apps_map {
                if date_key == &today_key
                    && day
                        .apps
                        .get(app_key)
                        .and_then(|e| e.source.as_deref())
                        == Some("live")
                {
                    continue;
                }
                let app_kwh = if parsed.has_energy_mj && info.2 > 0.0 {
                    info.2
                } else {
                    day_compute_pool * ((info.4 + info.6 as f64 * 30.0) / sum_weight)
                };
                let fg_sec = if info.4 > 0.0 {
                    info.4
                } else {
                    info.5 as f64 * 300.0
                };
                let bg_sec = (info.6 as f64 * 180.0 - fg_sec).max(0.0);
                let avg_w = if fg_sec + bg_sec > 0.0 {
                    (app_kwh * 3_600_000.0) / (fg_sec + bg_sec).max(60.0)
                } else {
                    2.0
                };

                day.apps.insert(
                    app_key.clone(),
                    AppAccumulated {
                        app_key: app_key.clone(),
                        name: info.0.clone(),
                        exe_name: info.1.clone(),
                        kwh: app_kwh,
                        foreground_sec: fg_sec,
                        background_sec: bg_sec,
                        peak_watts: (avg_w * 1.4 * 10.0).round() / 10.0,
                        sum_watts: avg_w * 60.0,
                        samples: 60,
                        cpu_kwh: if info.3 > 0.0 { info.3 } else { app_kwh * 0.65 },
                        gpu_kwh: if info.3 > 0.0 {
                            (app_kwh - info.3).max(0.0)
                        } else {
                            app_kwh * 0.35
                        },
                        category: info.7.clone(),
                        source: Some("srum-taskmgr".into()),
                    },
                );
                total_apps += 1;
            }

            // Populate hourly apps for each day/hour
            for h in 0..24u32 {
                if let Some(h_map) = by_day_hour.get(&(date_key.clone(), h)) {
                    let hb = &mut day.hours[h as usize];
                    let hb_apps = hb.apps.get_or_insert_with(HashMap::new);
                    let h_pool = hb.category_kwh.compute.max(0.005);
                    let h_w: f64 = h_map
                        .values()
                        .map(|a| if parsed.has_energy_mj && a.2 > 0.0 { a.2 } else { a.4 + 30.0 })
                        .sum::<f64>()
                        .max(1.0);
                    for (ak, info) in h_map {
                        if hb_apps
                            .get(ak)
                            .and_then(|e| e.source.as_deref())
                            == Some("live")
                        {
                            continue;
                        }
                        let akwh = if parsed.has_energy_mj && info.2 > 0.0 {
                            info.2
                        } else {
                            h_pool * ((info.4 + 30.0) / h_w)
                        };
                        let fg = if info.4 > 0.0 { info.4 } else { info.5 as f64 * 300.0 };
                        let bg = (info.6 as f64 * 180.0 - fg).max(0.0);
                        let aw = (akwh * 3_600_000.0) / (fg + bg).max(60.0);
                        hb_apps.insert(
                            ak.clone(),
                            HourAppAccumulated {
                                app_key: ak.clone(),
                                name: info.0.clone(),
                                exe_name: info.1.clone(),
                                kwh: akwh,
                                foreground_sec: fg,
                                background_sec: bg,
                                peak_watts: (aw * 1.4 * 10.0).round() / 10.0,
                                cpu_kwh: if info.3 > 0.0 { info.3 } else { akwh * 0.65 },
                                gpu_kwh: if info.3 > 0.0 {
                                    (akwh - info.3).max(0.0)
                                } else {
                                    akwh * 0.35
                                },
                                category: info.7.clone(),
                                source: Some("srum-taskmgr".into()),
                            },
                        );
                    }
                }
            }

            self.dirty_days.insert(date_key.clone(), true);
            days_touched += 1;
        }

        let status = TaskManagerSyncStatus {
            last_sync_ts: Local::now().timestamp_millis(),
            mode: "srum".into(),
            sessions_imported: self
                .task_manager_sync
                .as_ref()
                .map(|s| s.sessions_imported)
                .unwrap_or(0),
            days_imported: days_touched,
            apps_imported: total_apps,
            message: format!(
                "Đã nhập {} bản ghi SRUM Task Manager ({} ngày, {} lượt ứng dụng)",
                parsed.row_count, days_touched, total_apps
            ),
        };
        self.task_manager_sync = Some(status.clone());
        self.dirty_meta = true;
        self.flush();
        status
    }

    fn recompute_day_totals(day: &mut DayRecord) {
        let mut kwh = 0.0;
        let mut active_sec = 0.0;
        let mut samples = 0u64;
        let mut sum_watts = 0.0;
        let mut peak_watts = 0.0_f64;
        let mut cat = CategoryWatts::default();
        let mut has_live = false;
        let mut has_bf = false;
        let mut has_srum = false;

        for h in &day.hours {
            kwh += h.kwh;
            active_sec += h.active_sec;
            samples += h.samples;
            sum_watts += h.sum_watts;
            if h.peak_watts > peak_watts {
                peak_watts = h.peak_watts;
            }
            cat.compute += h.category_kwh.compute;
            cat.display += h.category_kwh.display;
            cat.peripheral += h.category_kwh.peripheral;
            cat.system += h.category_kwh.system;

            match h.source.as_deref() {
                Some("live") => has_live = true,
                Some("windows-eventlog") => has_bf = true,
                Some("srum-taskmgr") => has_srum = true,
                Some("mixed") => {
                    has_live = true;
                    has_bf = true;
                }
                _ => {}
            }
        }

        day.kwh = kwh;
        day.active_sec = active_sec;
        day.total_tracked_sec = day.total_tracked_sec.max(active_sec);
        day.samples = samples;
        day.sum_watts = sum_watts;
        day.peak_watts = peak_watts;
        day.category_kwh = cat;
        day.source = if has_srum {
            Some(if has_live { "mixed" } else { "srum-taskmgr" }.into())
        } else if has_live && has_bf {
            Some("mixed".into())
        } else if has_live {
            Some("live".into())
        } else if has_bf {
            Some("windows-eventlog".into())
        } else {
            None
        };
    }

    fn build_history_payload_with_icons(
        &self,
        app_icons: HashMap<String, String>,
    ) -> HistoryPayload {
        let mut mins = self.recent_minutes.clone();
        if self.cur_min_samples > 0 {
            let s = self.cur_min_samples as f64;
            let dt = Local
                .timestamp_millis_opt(self.cur_min_ts)
                .single()
                .unwrap_or_else(Local::now);
            mins.push(MinutePoint {
                ts: self.cur_min_ts,
                label: dt.format("%H:%M").to_string(),
                watts: ((self.cur_min_sum_w / s) * 10.0).round() / 10.0,
                kwh: self.cur_min_kwh,
                category_watts: CategoryWatts {
                    compute: self.cur_min_cat_sum.compute / s,
                    display: self.cur_min_cat_sum.display / s,
                    peripheral: self.cur_min_cat_sum.peripheral / s,
                    system: self.cur_min_cat_sum.system / s,
                },
            });
        }
        HistoryPayload {
            days: self.days.values().cloned().collect(),
            recent_minutes: mins,
            app_icons,
            baseline_profile: Some(self.baseline_profile.clone()),
            task_manager_sync: self.task_manager_sync.clone(),
        }
    }

    #[cfg(test)]
    pub fn build_history_payload(&self) -> HistoryPayload {
        self.build_history_payload_with_icons(self.app_icons.clone())
    }

    /// Builds the full initial HistoryPayload for a freshly opened Dashboard and records
    /// all included icon keys so subsequent periodic history events only send newly discovered deltas.
    pub fn build_initial_history_payload(&mut self) -> HistoryPayload {
        self.sent_icon_keys.clear();
        self.sent_icon_keys.extend(self.app_icons.keys().cloned());
        self.build_history_payload_with_icons(self.app_icons.clone())
    }

    /// Builds an incremental HistoryPayload containing only newly discovered `app_icons`
    /// not yet sent to the currently open Dashboard (avoids re-serializing ~1.3 MB of base64 PNGs).
    pub fn build_incremental_history_payload(&mut self) -> HistoryPayload {
        let mut delta_icons = HashMap::new();
        for (k, v) in &self.app_icons {
            if !self.sent_icon_keys.contains(k) {
                delta_icons.insert(k.clone(), v.clone());
            }
        }
        for k in delta_icons.keys() {
            self.sent_icon_keys.insert(k.clone());
        }
        self.build_history_payload_with_icons(delta_icons)
    }

    pub fn export_csv_to_path(&self, out_path: &Path) -> Result<(), String> {
        let mut lines = vec![
            "Date,kWh,Cost_VND,ActiveHours,AvgWatts,PeakWatts,Saved_kWh,Source".to_string(),
        ];
        for (date, d) in &self.days {
            let avg_w = if d.samples > 0 {
                d.sum_watts / d.samples as f64
            } else {
                0.0
            };
            let bill = calculate_pc_electricity_cost(d.kwh, &self.settings);
            lines.push(format!(
                "{},{:.4},{:.0},{:.2},{:.1},{:.1},{:.4},{}",
                date,
                d.kwh,
                bill.total_vnd,
                d.active_sec / 3600.0,
                avg_w,
                d.peak_watts,
                d.saved_kwh.unwrap_or(0.0),
                d.source.as_deref().unwrap_or("live")
            ));
        }
        fs::write(out_path, lines.join("\r\n")).map_err(|e| format!("write csv failed: {e}"))
    }

    pub fn reset_history(&mut self) {
        self.days.clear();
        self.recent_minutes.clear();
        self.baseline_profile = BaselineProfileState::default();
        self.task_manager_sync = None;
        self.backfilled_session_start_ms = 0;
        self.dirty_days.clear();
        let _ = self.conn.execute("DELETE FROM days", []);
        let _ = self.conn.execute(
            "DELETE FROM meta WHERE k IN ('baseline_profile', 'task_manager_sync', 'backfilled_session_start_ms')",
            [],
        );
    }

    pub fn flush(&mut self) {
        // Enforce 370-day retention
        while self.days.len() > 370 {
            if let Some(oldest) = self.days.keys().next().cloned() {
                self.days.remove(&oldest);
                let _ = self.conn.execute("DELETE FROM days WHERE date = ?1", params![oldest]);
            } else {
                break;
            }
        }

        if self.dirty_days.is_empty() && self.dirty_icons.is_empty() && !self.dirty_meta {
            return;
        }

        if let Ok(tx) = self.conn.transaction() {
            for date in self.dirty_days.keys() {
                if let Some(rec) = self.days.get(date) {
                    if let Ok(json) = serde_json::to_string(rec) {
                        let _ = tx.execute(
                            "INSERT INTO days (date, json) VALUES (?1, ?2) ON CONFLICT(date) DO UPDATE SET json = excluded.json",
                            params![date, json],
                        );
                    }
                }
            }
            for k in self.dirty_icons.keys() {
                if let Some(b64) = self.app_icons.get(k) {
                    let _ = tx.execute(
                        "INSERT INTO app_icons (app_key, icon_base64) VALUES (?1, ?2) ON CONFLICT(app_key) DO UPDATE SET icon_base64 = excluded.icon_base64",
                        params![k, b64],
                    );
                }
            }
            if self.dirty_meta {
                if let Ok(bp) = serde_json::to_string(&self.baseline_profile) {
                    let _ = tx.execute(
                        "INSERT INTO meta (k, v) VALUES ('baseline_profile', ?1) ON CONFLICT(k) DO UPDATE SET v = excluded.v",
                        params![bp],
                    );
                }
                if let Some(ref tm) = self.task_manager_sync {
                    if let Ok(s) = serde_json::to_string(tm) {
                        let _ = tx.execute(
                            "INSERT INTO meta (k, v) VALUES ('task_manager_sync', ?1) ON CONFLICT(k) DO UPDATE SET v = excluded.v",
                            params![s],
                        );
                    }
                }
                let _ = tx.execute(
                    "INSERT INTO meta (k, v) VALUES ('backfilled_session_start_ms', ?1) ON CONFLICT(k) DO UPDATE SET v = excluded.v",
                    params![self.backfilled_session_start_ms.to_string()],
                );
            }
            let _ = tx.commit();
        }
        self.dirty_days.clear();
        self.dirty_icons.clear();
        self.dirty_meta = false;
    }
}

fn is_specific_category(cat: &str) -> bool {
    matches!(cat, "game" | "browser" | "creative" | "dev" | "media")
}

fn merge_detected_category(existing: Option<&str>, incoming: Option<&str>) -> Option<String> {
    match (existing, incoming) {
        (_, Some(inc)) if is_specific_category(inc) => Some(inc.to_string()),
        (Some(ex), _) if is_specific_category(ex) => Some(ex.to_string()),
        (_, Some(inc)) if !inc.is_empty() => Some(inc.to_string()),
        (Some(ex), _) if !ex.is_empty() => Some(ex.to_string()),
        _ => None,
    }
}

fn merge_json(base: &mut serde_json::Value, patch: serde_json::Value) {
    match (base, patch) {
        (serde_json::Value::Object(b), serde_json::Value::Object(p)) => {
            for (k, v) in p {
                // Replace map-like overrides (componentOverrides, customAppCategories), hudPosition, arrays, or null cleanly; recurse nested settings objects
                if k == "componentOverrides"
                    || k == "customAppCategories"
                    || k == "hudPosition"
                    || !v.is_object()
                {
                    b.insert(k, v);
                } else if let Some(existing) = b.get_mut(&k) {
                    merge_json(existing, v);
                } else {
                    b.insert(k, v);
                }
            }
        }
        (b, p) => *b = p,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wall_estimate_counts_each_enabled_ac_accessory_once() {
        let tmp = std::env::temp_dir().join(format!(
            "wattpulse-ac-test-{}", Local::now().timestamp_nanos_opt().unwrap()
        ));
        {
            let mut store = EnergyStore::open(&tmp).unwrap();
            store.settings_mut().custom_accessories = [
                ("display", 35.0, true), ("display", 24.0, false), ("peripheral", 7.0, true),
            ].into_iter().map(|(category, watts, enabled)| crate::types::CustomAccessory {
                category: category.into(), watts, enabled, ..Default::default()
            }).collect();
            let snapshot = store.record_tick(&RawSensorTick::default(), None);
            assert_eq!(snapshot.display_watts, 35.0);
            assert_eq!(snapshot.wall_watts, 42.0);
        }
        let _ = fs::remove_dir_all(tmp);
    }

    #[test]
    fn migrates_legacy_history_json_into_sqlite_wal_without_data_loss() {
        let tmp = std::env::temp_dir().join(format!("wattpulse-db-test-{}", Local::now().timestamp_nanos_opt().unwrap_or(1)));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        let legacy_json = r#"{
            "version": 1,
            "days": {
                "2026-12-24": {
                    "date": "2026-12-24",
                    "kwh": 1.85,
                    "activeSec": 28800,
                    "totalTrackedSec": 28800,
                    "samples": 28800,
                    "sumWatts": 4320000,
                    "peakWatts": 265.0,
                    "categoryKwh": { "compute": 0.8, "display": 0.6, "peripheral": 0.05, "system": 0.4 },
                    "hours": [],
                    "apps": {
                        "Unknown": { "appKey": "Unknown", "name": "Unknown", "exeName": "Unknown", "kwh": 0.5, "foregroundSec": 100, "backgroundSec": 0, "peakWatts": 10, "sumWatts": 10, "samples": 1, "cpuKwh": 0.5, "gpuKwh": 0.0 },
                        "b1": { "appKey": "b1", "name": "b1", "exeName": "b1-Win64-Shipping.exe", "kwh": 0.9, "foregroundSec": 3600, "backgroundSec": 0, "peakWatts": 220, "sumWatts": 200, "samples": 1, "cpuKwh": 0.3, "gpuKwh": 0.6 }
                    }
                }
            },
            "appIcons": { "b1": "data:image/png;base64,AAA" }
        }"#;
        fs::write(tmp.join("history.json"), legacy_json).unwrap();

        {
            let store = EnergyStore::open(&tmp).unwrap();
            let hist = store.build_history_payload();
            assert_eq!(hist.days.len(), 1);
            assert_eq!(hist.days[0].date, "2026-12-24");
            assert!((hist.days[0].kwh - 1.85).abs() < 0.001);
            assert!(!hist.days[0].apps.contains_key("Unknown"));
            assert!(hist.days[0].apps.contains_key("black-myth-wukong"));
            assert_eq!(hist.app_icons.get("black-myth-wukong").map(String::as_str), Some("data:image/png;base64,AAA"));
        }

        // Re-opening from SQLite alone (even if history.json untouched) loads identically
        {
            let store2 = EnergyStore::open(&tmp).unwrap();
            let hist2 = store2.build_history_payload();
            assert_eq!(hist2.days.len(), 1);
            assert!(hist2.days[0].apps.contains_key("black-myth-wukong"));
        }

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn incremental_history_sends_full_icons_once_then_only_new_deltas_and_strips_sent_snapshot_icons() {
        let tmp = std::env::temp_dir().join(format!(
            "wattpulse-delta-icons-test-{}",
            Local::now().timestamp_nanos_opt().unwrap_or(2)
        ));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        let mut store = EnergyStore::open(&tmp).unwrap();

        // Tick 1 introduces Chrome with an icon
        let mut tick1 = RawSensorTick::default();
        tick1.ts = 1_766_600_000_000;
        tick1.apps.push(AppLiveMetric {
            app_key: "chrome".into(),
            name: "Google Chrome".into(),
            exe_name: "chrome.exe".into(),
            exe_path: r"C:\Program Files\Google\Chrome\Application\chrome.exe".into(),
            watts: 18.0,
            cpu_watts: 12.0,
            gpu_watts: 6.0,
            is_foreground: true,
            icon_base64: Some("data:image/png;base64,CHROME".into()),
            ..Default::default()
        });
        let snap1 = store.record_tick(&tick1, None);
        // Before Dashboard opens (get_initial_state), icon is still present on live snapshot
        assert_eq!(
            snap1.apps[0].icon_base64.as_deref(),
            Some("data:image/png;base64,CHROME")
        );

        // Dashboard opens -> get_initial_state sends full appIcons map
        let initial = store.build_initial_history_payload();
        assert_eq!(initial.app_icons.len(), 1);
        assert_eq!(
            initial.app_icons.get("chrome").map(String::as_str),
            Some("data:image/png;base64,CHROME")
        );

        // Next periodic history emit has ZERO icons when nothing new appeared
        let inc_empty = store.build_incremental_history_payload();
        assert!(inc_empty.app_icons.is_empty());

        // Subsequent live tick strips already-sent icon from snapshot.apps and detected_waste_apps
        let mut tick2 = tick1.clone();
        tick2.ts += 1500;
        tick2.apps.push(AppLiveMetric {
            app_key: "notepad".into(),
            name: "Notepad".into(),
            exe_name: "notepad.exe".into(),
            exe_path: r"C:\Windows\System32\notepad.exe".into(),
            watts: 2.0,
            cpu_watts: 2.0,
            icon_base64: Some("data:image/png;base64,NOTEPAD".into()),
            ..Default::default()
        });
        let mut snap2 = store.record_tick(&tick2, None);
        snap2.automation = Some(crate::types::AutomationLiveState {
            detected_waste_apps: vec![
                crate::types::DetectedWasteApp {
                    app_key: "chrome".into(),
                    name: "Google Chrome".into(),
                    icon_base64: Some("data:image/png;base64,CHROME".into()),
                    ..Default::default()
                },
                crate::types::DetectedWasteApp {
                    app_key: "notepad".into(),
                    name: "Notepad".into(),
                    icon_base64: Some("data:image/png;base64,NOTEPAD".into()),
                    ..Default::default()
                },
            ],
            ..Default::default()
        });
        store.strip_sent_icons_from_snapshot(&mut snap2);

        let chrome_live = snap2.apps.iter().find(|a| a.app_key == "chrome").unwrap();
        let notepad_live = snap2.apps.iter().find(|a| a.app_key == "notepad").unwrap();
        assert!(chrome_live.icon_base64.is_none());
        assert_eq!(
            notepad_live.icon_base64.as_deref(),
            Some("data:image/png;base64,NOTEPAD")
        );
        let waste = &snap2.automation.as_ref().unwrap().detected_waste_apps;
        assert!(waste[0].icon_base64.is_none());
        assert_eq!(
            waste[1].icon_base64.as_deref(),
            Some("data:image/png;base64,NOTEPAD")
        );

        // Incremental history emit sends ONLY the newly discovered notepad icon (delta!)
        let inc_delta = store.build_incremental_history_payload();
        assert_eq!(inc_delta.app_icons.len(), 1);
        assert_eq!(
            inc_delta.app_icons.get("notepad").map(String::as_str),
            Some("data:image/png;base64,NOTEPAD")
        );
        assert!(!inc_delta.app_icons.contains_key("chrome"));

        // Following incremental emit is empty again
        assert!(store.build_incremental_history_payload().app_icons.is_empty());

        // Closing and reopening Dashboard clears sent keys and re-delivers all icons
        store.clear_sent_icon_keys();
        let reopened = store.build_initial_history_payload();
        assert_eq!(reopened.app_icons.len(), 2);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn persists_detected_app_category_upgrades_and_custom_category_overrides() {
        let tmp = std::env::temp_dir().join(format!(
            "wattpulse-cat-persist-test-{}",
            Local::now().timestamp_nanos_opt().unwrap_or(3)
        ));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        {
            let mut store = EnergyStore::open(&tmp).unwrap();

            // Tick 1: custom-engine game starts briefly as unclassified "system"
            let mut tick1 = RawSensorTick::default();
            tick1.ts = 1_766_610_000_000;
            tick1.apps.push(AppLiveMetric {
                app_key: "my-vulkan-game".into(),
                name: "My Vulkan Game".into(),
                exe_name: "my_vulkan_game.exe".into(),
                exe_path: r"D:\Builds\my_vulkan_game.exe".into(),
                watts: 120.0,
                cpu_watts: 30.0,
                gpu_watts: 90.0,
                is_foreground: true,
                category: Some("system".into()),
                ..Default::default()
            });
            store.record_tick(&tick1, None);

            // Tick 2: behavioral fullscreen+GPU detector upgrades category to "game"
            let mut tick2 = tick1.clone();
            tick2.ts += 2000;
            tick2.apps[0].category = Some("game".into());
            store.record_tick(&tick2, None);

            // User sets a manual customAppCategories override and later clears it
            let updated = store.update_settings_from_value(serde_json::json!({
                "customAppCategories": { "my-tool": "creative", "my-game": "game" }
            }));
            assert_eq!(updated.custom_app_categories.get("my-tool").map(String::as_str), Some("creative"));
            assert_eq!(updated.custom_app_categories.get("my-game").map(String::as_str), Some("game"));

            let updated2 = store.update_settings_from_value(serde_json::json!({
                "customAppCategories": { "my-tool": "dev" }
            }));
            assert_eq!(updated2.custom_app_categories.get("my-tool").map(String::as_str), Some("dev"));
            assert!(!updated2.custom_app_categories.contains_key("my-game"));

            store.flush();
        }

            // Reopen from SQLite and verify both persisted app category and custom settings survive restart
        {
            let store2 = EnergyStore::open(&tmp).unwrap();
            let hist = store2.build_history_payload();
            assert_eq!(hist.days.len(), 1);
            let acc = hist.days[0].apps.get("my_vulkan_game").unwrap();
            assert_eq!(acc.category.as_deref(), Some("game"));
            assert_eq!(
                store2.settings().custom_app_categories.get("my-tool").map(String::as_str),
                Some("dev")
            );
            assert!(!store2.settings().custom_app_categories.contains_key("my-game"));
        }

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn laptop_battery_discharge_and_ac_charge_use_laptop_efficiency_model() {
        let tmp = std::env::temp_dir().join(format!(
            "wattpulse-laptop-test-{}",
            Local::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let mut store = EnergyStore::open(&tmp).unwrap();

        // 1. Laptop running on battery with real 17.2W discharge sensor & built-in eDP display
        let mut tick_batt = RawSensorTick::default();
        tick_batt.ts = 1_766_620_000_000;
        tick_batt.battery = Some(crate::types::BatteryTelemetry {
            present: true,
            ac_online: false,
            charging: false,
            percent: Some(74),
            discharge_watts: Some(17.2),
            charge_watts: None,
            system_input_watts: None,
        });
        tick_batt.components = vec![
            HardwareComponent {
                id: "cpu-0".into(),
                name: "Mobile CPU".into(),
                category: "compute".into(),
                sub_type: "cpu".into(),
                watts: 10.0,
                ..Default::default()
            },
            HardwareComponent {
                id: "display-0".into(),
                name: "Laptop Panel".into(),
                category: "display".into(),
                sub_type: "monitor".into(),
                connection_type: "Internal eDP (Laptop)".into(),
                watts: 4.8,
                ..Default::default()
            },
        ];
        let snap_batt = store.record_tick(&tick_batt, None);
        // Built-in panel is NOT double-counted as an external AC monitor; 17.2W / 0.86 = 20.0W
        assert!((snap_batt.wall_watts - 20.0).abs() < 0.2);
        assert!((snap_batt.psu_efficiency - 0.86).abs() < 0.01);
        assert!(snap_batt.battery.as_ref().map(|b| b.present).unwrap_or(false));

        // 2. Laptop plugged in & charging (+18W into battery) + 18W system load -> (36 / 0.90) = 40.0W
        let mut tick_ac = tick_batt.clone();
        tick_ac.ts += 2000;
        tick_ac.battery = Some(crate::types::BatteryTelemetry {
            present: true,
            ac_online: true,
            charging: true,
            percent: Some(75),
            discharge_watts: None,
            charge_watts: Some(18.0),
            system_input_watts: None,
        });
        tick_ac.components[0].watts = 13.2; // 13.2 + 4.8 (eDP) + 18.0 (charge) = 36.0W DC
        let snap_ac = store.record_tick(&tick_ac, None);
        assert!((snap_ac.wall_watts - 40.0).abs() < 0.2);
        assert!((snap_ac.psu_efficiency - 0.90).abs() < 0.01);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn fresh_install_starts_unset_and_employee_mode_blocks_ipc_tariff_and_mode_tampering() {
        let tmp = std::env::temp_dir().join(format!(
            "wattpulse-ent-lock-test-{}",
            Local::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let mut store = EnergyStore::open(&tmp).unwrap();
        assert_eq!(store.settings().enterprise.app_mode, "unset");

        // Enroll into locked enterprise_employee mode
        store.settings_mut().enterprise.app_mode = "enterprise_employee".into();
        store.settings_mut().enterprise.org_name = "Acme Corp".into();
        store.settings_mut().enterprise.policy.lock_employee_settings = true;
        store.settings_mut().tariff_mode = "fixed".into();
        store.settings_mut().fixed_rate_vnd = 4000.0;
        store.settings_mut().vat_percent = 10.0;
        store.set_enterprise_device_token("wp_dev_secret_token");
        store.save_settings();

        // Attempt to tamper via generic update_settings IPC patch
        let after = store.update_settings_from_value(serde_json::json!({
            "tariffMode": "evn-5-tier",
            "fixedRateVnd": 500.0,
            "vatPercent": 0.0,
            "theme": "light",
            "enterprise": {
                "appMode": "enterprise_admin",
                "orgName": "Hacked"
            }
        }));

        // Theme update allowed, but enterprise mode and company tariff MUST remain locked!
        assert_eq!(after.theme, "light");
        assert_eq!(after.enterprise.app_mode, "enterprise_employee");
        assert_eq!(after.enterprise.org_name, "Acme Corp");
        assert_eq!(after.tariff_mode, "fixed");
        assert_eq!(after.fixed_rate_vnd, 4000.0);
        assert_eq!(after.vat_percent, 10.0);
        // Device token stays private in meta, never inside AppSettings JSON
        let serialized_settings = serde_json::to_string(&after).unwrap();
        assert!(!serialized_settings.contains("wp_dev_secret_token"));
        assert_eq!(
            store.enterprise_device_token().as_deref(),
            Some("wp_dev_secret_token")
        );

        let _ = fs::remove_dir_all(&tmp);
    }
}

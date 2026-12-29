use chrono::{DateTime, Local, NaiveDate, TimeZone, Timelike};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::app_catalog::canonicalize_app_identity;
use crate::savings::TickSavingsEvaluation;
use crate::secret_store::{is_sealed_blob, OsSecretBackend, SecretBackend};
use crate::sleep::{
    active_avg_watts, active_kwh_of, compute_live_tick_encroachment,
    reconcile_hour_bucket_sleep_and_active, reconcile_smart_plug_sleep_gap,
    resolve_sleep_wall_power, split_sleep_category_kwh, PlugCounterKind, SleepPowerModelInput,
    SleepState, SmartPlugSleepGapInput, LAPTOP_CHARGER_EFFICIENCY,
};
use crate::srum::{SrumParseResult, WindowsBackfillPayload};
use crate::tariff::{
    calculate_pc_electricity_cost, compute_psu_efficiency_at_load, get_billing_cycle_for_date,
    get_current_billing_cycle, get_marginal_rate_vnd_per_kwh, kwh_to_vnd,
};
use crate::types::{
    AppAccumulated, AppLiveMetric, AppSettings, BaselineProfileState, CategoryWatts, DayRecord,
    HardwareComponent, HistoryPayload, HourAppAccumulated, HourBucket, LiveSavingsSummary,
    LiveSnapshot, MinutePoint, RawSensorTick, SmartPlugLiveStatus, TaskManagerSyncStatus,
};

pub fn local_date_key(ts_ms: i64) -> String {
    let res = Local.timestamp_millis_opt(ts_ms);
    let dt: DateTime<Local> = res
        .earliest()
        .or_else(|| res.latest())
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
            sleep_sec: None,
            sleep_kwh: None,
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
        sleep_sec: None,
        sleep_kwh: None,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartPlugAnchor {
    pub ts_ms: i64,
    pub energy_kwh: f64,
    pub counter_kind: String, // "lifetime" | "daily"
    pub month_energy_kwh: Option<f64>,
    pub local_date: String,  // YYYY-MM-DD
    pub local_month: String, // YYYY-MM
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
    last_external_monitor_count: u32,
    last_is_laptop: bool,
    last_ac_online: bool,
    last_battery_wh: Option<f64>,
    last_plug_anchor: Option<SmartPlugAnchor>,
    last_reconciled_wake_end_ms: i64,
    dirty_days: HashMap<String, bool>,
    dirty_icons: HashMap<String, bool>,
    dirty_meta: bool,
    sent_icon_keys: HashSet<String>,
    enterprise_generation: u64,
    smart_plug_secret_error: Option<String>,
    legacy_unmigrated_plug_pw: Option<String>,
}

impl EnergyStore {
    pub fn open(base_dir: &Path) -> Result<Self, String> {
        Self::open_with_backend(base_dir, &OsSecretBackend)
    }

    pub(crate) fn open_with_backend(
        base_dir: &Path,
        backend: &dyn SecretBackend,
    ) -> Result<Self, String> {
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
            last_external_monitor_count: 1,
            last_is_laptop: false,
            last_ac_online: true,
            last_battery_wh: None,
            last_plug_anchor: None,
            last_reconciled_wake_end_ms: 0,
            dirty_days: HashMap::new(),
            dirty_icons: HashMap::new(),
            dirty_meta: false,
            sent_icon_keys: HashSet::new(),
            enterprise_generation: 0,
            smart_plug_secret_error: None,
            legacy_unmigrated_plug_pw: None,
        };

        store.load_or_migrate()?;
        let _ = store.migrate_legacy_secrets_with_backend(backend);
        Ok(store)
    }

    fn read_meta(&self, key: &str) -> Option<String> {
        self.conn
            .query_row("SELECT v FROM meta WHERE k = ?1", params![key], |row| row.get(0))
            .ok()
    }

    fn write_meta(&self, key: &str, val: &str) {
        let _ = self.write_meta_checked(key, val);
    }

    fn write_meta_checked(&self, key: &str, val: &str) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO meta (k, v) VALUES (?1, ?2) ON CONFLICT(k) DO UPDATE SET v = excluded.v",
                params![key, val],
            )
            .map(|_| ())
            .map_err(|e| format!("SQLite write_meta({key}) thất bại: {e}"))
    }

    fn delete_meta_checked(&self, key: &str) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM meta WHERE k = ?1", params![key])
            .map(|_| ())
            .map_err(|e| format!("SQLite delete_meta({key}) thất bại: {e}"))
    }

    fn with_savepoint<T, F>(&self, name: &str, f: F) -> Result<T, String>
    where
        F: FnOnce() -> Result<T, String>,
    {
        self.conn
            .execute_batch(&format!("SAVEPOINT {name};"))
            .map_err(|e| format!("SQLite SAVEPOINT {name} thất bại: {e}"))?;
        match f() {
            Ok(v) => {
                self.conn
                    .execute_batch(&format!("RELEASE SAVEPOINT {name};"))
                    .map_err(|e| format!("SQLite RELEASE {name} thất bại: {e}"))?;
                Ok(v)
            }
            Err(err) => {
                let _ = self
                    .conn
                    .execute_batch(&format!("ROLLBACK TO SAVEPOINT {name}; RELEASE SAVEPOINT {name};"));
                Err(err)
            }
        }
    }

    fn with_savepoint_mut<T, F>(&mut self, name: &str, f: F) -> Result<T, String>
    where
        F: FnOnce(&mut Self) -> Result<T, String>,
    {
        self.conn
            .execute_batch(&format!("SAVEPOINT {name};"))
            .map_err(|e| format!("SQLite SAVEPOINT {name} thất bại: {e}"))?;
        match f(self) {
            Ok(v) => {
                self.conn
                    .execute_batch(&format!("RELEASE SAVEPOINT {name};"))
                    .map_err(|e| format!("SQLite RELEASE {name} thất bại: {e}"))?;
                Ok(v)
            }
            Err(err) => {
                let _ = self
                    .conn
                    .execute_batch(&format!("ROLLBACK TO SAVEPOINT {name}; RELEASE SAVEPOINT {name};"));
                Err(err)
            }
        }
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
        if let Some(pa) = self.read_meta("smart_plug_anchor") {
            if let Ok(parsed) = serde_json::from_str::<SmartPlugAnchor>(&pa) {
                self.last_plug_anchor = Some(parsed);
            }
        }
        if let Some(rw) = self.read_meta("last_reconciled_wake_end_ms") {
            self.last_reconciled_wake_end_ms = rw.parse::<i64>().unwrap_or(0);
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

    pub fn enterprise_generation(&self) -> u64 {
        self.enterprise_generation
    }

    pub fn bump_enterprise_generation(&mut self) -> u64 {
        self.enterprise_generation = self.enterprise_generation.saturating_add(1);
        self.enterprise_generation
    }

    pub fn has_smart_plug_secret(&self) -> bool {
        self.settings
            .smart_plug
            .password
            .as_deref()
            .is_some_and(|p| !p.trim().is_empty())
            || self.legacy_unmigrated_plug_pw.is_some()
            || self
                .read_meta("smart_plug_secret")
                .is_some_and(|v| !v.trim().is_empty())
    }

    pub fn smart_plug_secret_error(&self) -> Option<&str> {
        self.smart_plug_secret_error.as_deref()
    }

    pub fn update_settings_from_value(&mut self, patch: serde_json::Value) -> AppSettings {
        self.update_settings_from_value_checked(patch)
            .unwrap_or_else(|_| self.settings.clone())
    }

    pub fn update_settings_from_value_checked(
        &mut self,
        mut patch: serde_json::Value,
    ) -> Result<AppSettings, String> {
        self.update_settings_from_value_with_backend(&OsSecretBackend, &mut patch)
    }

    pub fn update_settings_from_value_with_backend(
        &mut self,
        backend: &dyn SecretBackend,
        patch: &mut serde_json::Value,
    ) -> Result<AppSettings, String> {
        // Security invariant: generic `update_settings` IPC can NEVER overwrite `enterprise` mode/policy,
        // and cannot tamper with company-managed electricity pricing while locked in Employee mode.
        let mut plug_password_action: Option<Option<String>> = None;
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
            if let Some(sp) = obj.get_mut("smartPlug").and_then(|v| v.as_object_mut()) {
                sp.remove("hasPassword");
                if let Some(pw_val) = sp.remove("password") {
                    if let Some(s) = pw_val.as_str() {
                        let t = s.trim();
                        if t.is_empty() {
                            plug_password_action = Some(None);
                        } else {
                            plug_password_action = Some(Some(t.to_string()));
                        }
                    } else if pw_val.is_null() {
                        plug_password_action = Some(None);
                    }
                }
            }
        }

        let prev_settings = self.settings.clone();
        let prev_err = self.smart_plug_secret_error.clone();
        let prev_legacy_pw = self.legacy_unmigrated_plug_pw.clone();

        let preserved_pw = self.settings.smart_plug.password.clone();
        let mut cur_val =
            serde_json::to_value(&self.settings).map_err(|e| format!("Serialize settings: {e}"))?;
        merge_json(&mut cur_val, patch.clone());
        let mut candidate: AppSettings =
            serde_json::from_value(cur_val).map_err(|e| format!("Invalid settings patch: {e}"))?;

        if plug_password_action.is_none() && self.has_smart_plug_secret() {
            let candidate_target =
                crate::smart_plug::canonical_smart_plug_target(&candidate.smart_plug);
            let bound_target = self
                .read_smart_plug_secret_target()
                .unwrap_or_else(|| crate::smart_plug::canonical_smart_plug_target(&prev_settings.smart_plug));
            if candidate_target != bound_target {
                return Err(
                    "Bạn đã thay đổi địa chỉ, cổng, đường dẫn hoặc tài khoản ổ cắm đang lưu mật khẩu. Hãy nhập lại mật khẩu/token cho đích mới hoặc xóa thông tin xác thực trước."
                        .into(),
                );
            }
            candidate.smart_plug.password = preserved_pw;
        } else {
            candidate.smart_plug.password = None;
        }

        let res = self.with_savepoint_mut("wp_update_settings", |this| {
            this.settings = candidate;
            match plug_password_action {
                Some(Some(new_pw)) => {
                    this.set_smart_plug_secret_with_backend(backend, &new_pw)?;
                }
                Some(None) => {
                    this.clear_smart_plug_secret_with_backend(backend)?;
                }
                None => {
                    this.save_settings_checked()?;
                }
            }
            Ok(this.settings.clone())
        });

        if res.is_err() {
            // Roll back in-memory state cleanly so failed replacement never reactivates stale secret
            self.settings = prev_settings;
            self.smart_plug_secret_error = prev_err;
            self.legacy_unmigrated_plug_pw = prev_legacy_pw;
        }
        res
    }

    pub fn enterprise_device_token(&self) -> Option<String> {
        self.enterprise_device_token_with_backend(&OsSecretBackend)
    }

    pub fn enterprise_device_token_with_backend(&self, backend: &dyn SecretBackend) -> Option<String> {
        let raw = self.read_meta("enterprise_device_token")?;
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        if is_sealed_blob(trimmed) {
            backend
                .unseal("enterprise_device_token", trimmed)
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        } else {
            // Legacy plaintext token: migrate to OS secret store on read, or fail closed if keyring fails.
            let sealed = backend.seal("enterprise_device_token", trimmed).ok()?;
            self.write_meta_checked("enterprise_device_token", &sealed).ok()?;
            Some(trimmed.to_string())
        }
    }

    pub fn set_enterprise_device_token(&self, token: &str) -> Result<(), String> {
        self.set_enterprise_device_token_with_backend(&OsSecretBackend, token)
    }

    pub fn set_enterprise_device_token_with_backend(
        &self,
        backend: &dyn SecretBackend,
        token: &str,
    ) -> Result<(), String> {
        let trimmed = token.trim();
        if trimmed.is_empty() {
            return Err("Token thiết bị trống.".into());
        }
        let prev_ref = self.read_meta("enterprise_device_token");
        let new_ref = backend.seal("enterprise_device_token", trimmed)?;
        let res = self.with_savepoint("wp_set_ent_tok", || {
            self.write_meta_checked("enterprise_device_token", &new_ref)
        });
        match res {
            Ok(()) => {
                if let Some(old) = prev_ref {
                    if old != new_ref {
                        let _ = backend.delete_ref(&old);
                    }
                }
                Ok(())
            }
            Err(err) => {
                let _ = backend.delete_ref(&new_ref);
                Err(err)
            }
        }
    }

    pub fn clear_enterprise_device_token_checked(&self) -> Result<(), String> {
        self.clear_enterprise_device_token_with_backend(&OsSecretBackend)
    }

    pub fn clear_enterprise_device_token_with_backend(
        &self,
        backend: &dyn SecretBackend,
    ) -> Result<(), String> {
        let prev_ref = self.read_meta("enterprise_device_token");
        self.with_savepoint("wp_clear_ent_tok", || {
            self.delete_meta_checked("enterprise_device_token")
        })?;
        if let Some(old) = prev_ref {
            backend.delete_ref(&old)?;
        }
        Ok(())
    }

    pub fn enterprise_local_opt_out_checked(&mut self) -> Result<AppSettings, String> {
        self.enterprise_local_opt_out_with_backend(&OsSecretBackend)
    }

    pub fn enterprise_local_opt_out_with_backend(
        &mut self,
        backend: &dyn SecretBackend,
    ) -> Result<AppSettings, String> {
        let prev_settings = self.settings.clone();
        let prev_ref = self.read_meta("enterprise_device_token");
        let res = self.with_savepoint_mut("wp_ent_opt_out", |this| {
            this.delete_meta_checked("enterprise_device_token")?;
            this.settings.enterprise = crate::types::EnterpriseSettings::default();
            this.settings.enterprise.app_mode = "personal".into();
            this.save_settings_checked()?;
            this.enterprise_generation = this.enterprise_generation.saturating_add(1);
            Ok(this.settings.clone())
        });
        match res {
            Ok(saved) => {
                if let Some(old) = prev_ref {
                    backend.delete_ref(&old)?;
                }
                Ok(saved)
            }
            Err(err) => {
                self.settings = prev_settings;
                Err(err)
            }
        }
    }

    fn read_smart_plug_secret_target(&self) -> Option<(String, String, u16, String, String)> {
        let raw = self.read_meta("smart_plug_secret_target")?;
        serde_json::from_str(&raw).ok()
    }

    pub fn commit_enterprise_enrollment_checked<F>(
        &mut self,
        token: &str,
        update_fn: F,
    ) -> Result<AppSettings, String>
    where
        F: FnOnce(&mut AppSettings),
    {
        self.commit_enterprise_enrollment_with_backend(&OsSecretBackend, token, update_fn)
    }

    pub fn commit_enterprise_enrollment_with_backend<F>(
        &mut self,
        backend: &dyn SecretBackend,
        token: &str,
        update_fn: F,
    ) -> Result<AppSettings, String>
    where
        F: FnOnce(&mut AppSettings),
    {
        let trimmed = token.trim();
        if trimmed.is_empty() {
            return Err("Token thiết bị trống.".into());
        }
        let prev_ref = self.read_meta("enterprise_device_token");
        let new_ref = backend.seal("enterprise_device_token", trimmed)?;
        let prev_settings = self.settings.clone();
        let res = self.with_savepoint_mut("wp_commit_enroll", |this| {
            this.write_meta_checked("enterprise_device_token", &new_ref)?;
            update_fn(&mut this.settings);
            this.save_settings_checked()?;
            this.enterprise_generation = this.enterprise_generation.saturating_add(1);
            Ok(this.settings.clone())
        });
        match res {
            Ok(saved) => {
                if let Some(old) = prev_ref {
                    if old != new_ref {
                        let _ = backend.delete_ref(&old);
                    }
                }
                Ok(saved)
            }
            Err(err) => {
                self.settings = prev_settings;
                let _ = backend.delete_ref(&new_ref);
                Err(err)
            }
        }
    }

    pub fn set_smart_plug_secret_with_backend(
        &mut self,
        backend: &dyn SecretBackend,
        password: &str,
    ) -> Result<(), String> {
        let trimmed = password.trim();
        if trimmed.is_empty() {
            return self.clear_smart_plug_secret_with_backend(backend);
        }
        let prev_ref = self.read_meta("smart_plug_secret");
        let new_ref = backend.seal("smart_plug_secret", trimmed)?;
        let target_json = serde_json::to_string(
            &crate::smart_plug::canonical_smart_plug_target(&self.settings.smart_plug),
        )
        .map_err(|e| format!("Serialize smart_plug_secret_target: {e}"))?;
        let res = self.with_savepoint_mut("wp_set_plug_secret", |this| {
            this.write_meta_checked("smart_plug_secret", &new_ref)?;
            this.write_meta_checked("smart_plug_secret_target", &target_json)?;
            this.settings.smart_plug.password = Some(trimmed.to_string());
            this.legacy_unmigrated_plug_pw = None;
            this.smart_plug_secret_error = None;
            this.save_settings_checked()
        });
        match res {
            Ok(()) => {
                if let Some(old) = prev_ref {
                    if old != new_ref {
                        let _ = backend.delete_ref(&old);
                    }
                }
                Ok(())
            }
            Err(err) => {
                let _ = backend.delete_ref(&new_ref);
                Err(err)
            }
        }
    }

    pub fn clear_smart_plug_secret_with_backend(
        &mut self,
        backend: &dyn SecretBackend,
    ) -> Result<(), String> {
        let prev_ref = self.read_meta("smart_plug_secret");
        self.with_savepoint_mut("wp_clear_plug_secret", |this| {
            this.delete_meta_checked("smart_plug_secret")?;
            this.delete_meta_checked("smart_plug_secret_target")?;
            this.settings.smart_plug.username = None;
            this.settings.smart_plug.password = None;
            this.legacy_unmigrated_plug_pw = None;
            this.smart_plug_secret_error = None;
            this.save_settings_checked()
        })?;
        if let Some(old) = prev_ref {
            backend.delete_ref(&old)?;
        }
        Ok(())
    }

    /// Migrates legacy plaintext `enterprise_device_token` and `settings.smart_plug.password`
    /// into the OS credential store, failing closed if the keyring is unavailable while
    /// preserving legacy on-disk settings intact (never silently dropping or downgrading).
    pub fn migrate_legacy_secrets_with_backend(
        &mut self,
        backend: &dyn SecretBackend,
    ) -> Result<(), String> {
        let mut first_err: Option<String> = None;

        if let Some(raw_tok) = self.read_meta("enterprise_device_token") {
            let t = raw_tok.trim();
            if !t.is_empty() && !is_sealed_blob(t) {
                match backend.seal("enterprise_device_token", t) {
                    Ok(sealed) => {
                        if let Err(e) = self.write_meta_checked("enterprise_device_token", &sealed) {
                            first_err = Some(e);
                        }
                    }
                    Err(e) => {
                        first_err = Some(e);
                    }
                }
            }
        }

        if let Some(legacy_pw) = self
            .settings
            .smart_plug
            .password
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
        {
            match backend.seal("smart_plug_secret", &legacy_pw) {
                Ok(sealed) => {
                    let target_json = serde_json::to_string(
                        &crate::smart_plug::canonical_smart_plug_target(&self.settings.smart_plug),
                    )
                    .map_err(|e| format!("Serialize smart_plug_secret_target: {e}"))?;
                    let res = self.with_savepoint_mut("wp_mig_plug_secret", |this| {
                        this.write_meta_checked("smart_plug_secret", &sealed)?;
                        this.write_meta_checked("smart_plug_secret_target", &target_json)?;
                        this.legacy_unmigrated_plug_pw = None;
                        this.smart_plug_secret_error = None;
                        this.save_settings_checked()
                    });
                    if let Err(e) = res {
                        self.settings.smart_plug.password = None;
                        self.legacy_unmigrated_plug_pw = Some(legacy_pw);
                        self.smart_plug_secret_error = Some(e.clone());
                        if first_err.is_none() {
                            first_err = Some(e);
                        }
                    }
                }
                Err(e) => {
                    // Fail closed: keep password inactive in RAM, block unauth downgrade,
                    // and preserve legacy plaintext on disk so unrelated save_settings never drops it.
                    self.settings.smart_plug.password = None;
                    self.legacy_unmigrated_plug_pw = Some(legacy_pw);
                    self.smart_plug_secret_error = Some(e.clone());
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                }
            }
        } else if let Some(sealed_pw) = self.read_meta("smart_plug_secret") {
            if is_sealed_blob(&sealed_pw) {
                let current_target =
                    crate::smart_plug::canonical_smart_plug_target(&self.settings.smart_plug);
                if let Some(bound_target) = self.read_smart_plug_secret_target() {
                    if bound_target != current_target {
                        self.settings.smart_plug.password = None;
                        self.smart_plug_secret_error = Some(
                            "Đích ổ cắm không khớp với bí mật đã lưu; từ chối dùng lại mật khẩu cũ."
                                .into(),
                        );
                        return Err(self.smart_plug_secret_error.clone().unwrap());
                    }
                }
                match backend.unseal("smart_plug_secret", &sealed_pw) {
                    Ok(plain) if !plain.trim().is_empty() => {
                        self.settings.smart_plug.password = Some(plain.trim().to_string());
                        self.smart_plug_secret_error = None;
                    }
                    Ok(_) => {
                        self.settings.smart_plug.password = None;
                    }
                    Err(e) => {
                        self.settings.smart_plug.password = None;
                        self.smart_plug_secret_error = Some(e.clone());
                        if first_err.is_none() {
                            first_err = Some(e);
                        }
                    }
                }
            }
        }

        if let Some(err) = first_err {
            Err(err)
        } else {
            Ok(())
        }
    }

    pub fn save_settings(&self) {
        let _ = self.save_settings_checked();
    }

    pub fn save_settings_checked(&self) -> Result<(), String> {
        let mut persisted = self.settings.clone();
        // Never persist smart plug password in plaintext unless legacy migration failed
        // and the unmigrated secret must be preserved without activating it.
        persisted.smart_plug.password = self.legacy_unmigrated_plug_pw.clone();
        persisted.smart_plug.has_password = None;
        let s = serde_json::to_string(&persisted)
            .map_err(|e| format!("Serialize settings thất bại: {e}"))?;
        self.write_meta_checked("settings", &s)
    }

    pub fn settings_mut(&mut self) -> &mut AppSettings {
        &mut self.settings
    }

    #[cfg(test)]
    pub fn record_tick(
        &mut self,
        raw: &RawSensorTick,
        smart_plug_opt: Option<SmartPlugLiveStatus>,
    ) -> LiveSnapshot {
        self.record_tick_with_options(raw, smart_plug_opt, false)
    }

    pub fn record_tick_with_options(
        &mut self,
        raw: &RawSensorTick,
        smart_plug_opt: Option<SmartPlugLiveStatus>,
        monitor_off_by_saver: bool,
    ) -> LiveSnapshot {
        const MAX_SANE_COMPONENT_WATTS: f64 = 1500.0;
        const MAX_SANE_WALL_WATTS: f64 = 3500.0;
        const MAX_SANE_PLUG_WATTS: f64 = 5000.0;
        let sanitize_comp_w = |v: f64| -> f64 {
            if v.is_finite() && (0.0..=MAX_SANE_COMPONENT_WATTS).contains(&v) {
                v
            } else {
                0.0
            }
        };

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
        let mut external_monitor_count = 0u32;
        let mut peripheral_w = 0.0_f64;
        let mut cat_w = CategoryWatts::default();

        for c in &raw.components {
            let ov = self.settings.component_overrides.get(&c.id);
            let enabled = ov.and_then(|o| o.enabled).unwrap_or(true);
            let raw_w = if !enabled {
                0.0
            } else if let Some(ov_w) = ov.and_then(|o| o.watts) {
                ov_w
            } else {
                c.watts
            };
            let mut w = sanitize_comp_w(raw_w);

            let mut item = c.clone();
            let conn_low = item.connection_type.to_lowercase();
            let is_internal_display = conn_low.contains("internal")
                || conn_low.contains("edp")
                || conn_low.contains("built-in")
                || conn_low.contains("laptop");
            if enabled && item.category == "display" && !is_internal_display && monitor_off_by_saver {
                w = w.min(0.5);
                item.status = "standby".into();
            }

            item.base_watts = Some(sanitize_comp_w(c.watts));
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
                        if is_internal_display {
                            // Built-in laptop panels run off the laptop DC rail, not a separate AC plug.
                            dc_internal_w += w;
                        } else {
                            external_display_ac_w += w;
                            external_monitor_count += 1;
                        }
                    }
                    "peripheral" => {
                        // Only USB-powered peripherals draw from PC PSU DC rail; battery-powered
                        // Bluetooth devices do not draw AC wall power and must not inflate cat_w.
                        if item.connection_type.contains("USB") {
                            peripheral_w += w;
                            cat_w.peripheral += w;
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
                        external_monitor_count += 1;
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

        let estimated_wall_w = (pc_ac_w + external_display_ac_w + other_ac_w).clamp(0.0, MAX_SANE_WALL_WATTS);
        let mut wall_w = estimated_wall_w;
        let mut final_smart_plug = smart_plug_opt;

        // 3. Optional Smart Plug LAN true AC wall override (Shelly / Tapo / Tasmota / HA)
        if let Some(ref mut sp) = final_smart_plug {
            if sp.enabled && sp.connected {
                if let Some(plug_w) = sp.wall_watts {
                    if plug_w.is_finite() && plug_w > 5.0 && plug_w <= MAX_SANE_PLUG_WATTS {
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

        if !wall_w.is_finite() || wall_w < 0.0 {
            wall_w = 0.0;
        }
        // Keep category_watts strictly consistent with wall_w (handles laptop battery/adapter
        // overrides and negative smart-plug residuals so parts always sum to total wall draw).
        let pre_scale_cat_sum = cat_w.compute + cat_w.display + cat_w.peripheral + cat_w.system;
        if pre_scale_cat_sum > 0.1 && wall_w > 0.0 && (pre_scale_cat_sum - wall_w).abs() > 0.5 {
            let k = wall_w / pre_scale_cat_sum;
            cat_w.compute *= k;
            cat_w.display *= k;
            cat_w.peripheral *= k;
            cat_w.system *= k;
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
            let clean_cpu_w = sanitize_comp_w(a.cpu_watts);
            let clean_gpu_w = sanitize_comp_w(a.gpu_watts);
            let clean_total_w = if a.watts.is_finite() && (0.0..=MAX_SANE_COMPONENT_WATTS).contains(&a.watts) {
                a.watts
            } else {
                clean_cpu_w + clean_gpu_w
            };
            if let Some(prev) = canonical_apps.get_mut(&id.app_key) {
                prev.watts += clean_total_w;
                prev.cpu_watts += clean_cpu_w;
                prev.gpu_watts += clean_gpu_w;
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
                        watts: clean_total_w,
                        cpu_watts: clean_cpu_w,
                        gpu_watts: clean_gpu_w,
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

        // Track chassis / AC / battery / monitor hardware truth for sleep modeling
        self.last_external_monitor_count = external_monitor_count;
        if let Some(ref batt) = raw.battery {
            self.last_is_laptop = batt.present;
            self.last_ac_online = batt.ac_online;
            self.last_battery_wh = batt.remaining_wh;
        } else {
            self.last_is_laptop = false;
            self.last_ac_online = true;
            self.last_battery_wh = None;
        }

        // Update Smart Plug cumulative energy anchor on EVERY valid live tick so
        // unattended maintenance wakes (e.g. 3 AM Windows Update) are never double-counted.
        if let Some(ref sp) = final_smart_plug {
            if sp.enabled && sp.connected {
                if let Some(ekwh) = sp.energy_kwh {
                    let dt_loc = Local
                        .timestamp_millis_opt(now_ms)
                        .earliest()
                        .unwrap_or_else(Local::now);
                    let kind = sp
                        .energy_counter_kind
                        .clone()
                        .unwrap_or_else(|| "lifetime".into());
                    self.last_plug_anchor = Some(SmartPlugAnchor {
                        ts_ms: now_ms,
                        energy_kwh: ekwh,
                        counter_kind: kind,
                        month_energy_kwh: sp.month_energy_kwh,
                        local_date: dt_loc.format("%Y-%m-%d").to_string(),
                        local_month: dt_loc.format("%Y-%m").to_string(),
                    });
                    self.dirty_meta = true;
                }
            }
        }

        // 5. Integrate energy into DayRecord & HourBucket
        let dt_local: DateTime<Local> = Local
            .timestamp_millis_opt(now_ms)
            .earliest()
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

        let hb = &mut day.hours[hour];
        let prev_hb_active = hb.active_sec;
        let prev_live = hb.live_sec.unwrap_or(0.0);
        let prev_bf = hb.backfilled_sec.unwrap_or(0.0);
        let prev_sleep_sec = hb.sleep_sec.unwrap_or(0.0);
        let prev_sleep_kwh = hb.sleep_kwh.unwrap_or(0.0);

        // Enforce 3-state simplex (Live + Backfill + Sleep <= 3600s) with dominance Live > Sleep > Backfill.
        let enc = compute_live_tick_encroachment(
            prev_live,
            prev_bf,
            prev_sleep_sec,
            prev_sleep_kwh,
            dt_sec,
        );
        let mut trimmed_backfill = enc.trimmed_any;
        if enc.active_energy_cut_frac > 0.0 {
            let prev_active_kwh = active_kwh_of(hb.kwh, hb.sleep_kwh);
            let cut_active_kwh = (prev_active_kwh * enc.active_energy_cut_frac).max(0.0);
            if cut_active_kwh > 0.0 && prev_active_kwh > 0.0 {
                // Trim ONLY active energy & active category portions, never scaling sleep_kwh!
                let prev_comp = hb.category_kwh.compute;
                let prev_peri = hb.category_kwh.peripheral;
                let keep_act = (1.0 - enc.active_energy_cut_frac).clamp(0.0, 1.0);
                let cut_comp = (prev_comp * (1.0 - keep_act)).min(prev_comp);
                let cut_peri = (prev_peri * (1.0 - keep_act)).min(prev_peri);
                hb.category_kwh.compute = (prev_comp - cut_comp).max(0.0);
                hb.category_kwh.peripheral = (prev_peri - cut_peri).max(0.0);

                let rem_cut = (cut_active_kwh - cut_comp - cut_peri).max(0.0);
                let ds_sum = (hb.category_kwh.display + hb.category_kwh.system).max(0.0);
                let ds_active_avail = (ds_sum - prev_sleep_kwh).max(0.0);
                let ds_cut = rem_cut.min(ds_active_avail);
                if ds_cut > 0.0 && ds_sum > 1e-12 {
                    let d_share = hb.category_kwh.display / ds_sum;
                    let cut_d = (ds_cut * d_share).min(hb.category_kwh.display);
                    let cut_s = (ds_cut - cut_d).min(hb.category_kwh.system);
                    hb.category_kwh.display = (hb.category_kwh.display - cut_d).max(0.0);
                    hb.category_kwh.system = (hb.category_kwh.system - cut_s).max(0.0);
                }
                hb.kwh = (hb.kwh - cut_active_kwh).max(prev_sleep_kwh);
            }
            hb.backfilled_sec = Some(enc.next_bf_sec);
        }
        if enc.sleep_energy_trim_kwh > 0.0 {
            let trim_s = enc.sleep_energy_trim_kwh.min(prev_sleep_kwh);
            hb.sleep_kwh = Some((prev_sleep_kwh - trim_s).max(0.0));
            hb.sleep_sec = Some(enc.next_sleep_sec);
            hb.kwh = (hb.kwh - trim_s).max(0.0);
            let cut_sys = trim_s.min(hb.category_kwh.system);
            hb.category_kwh.system = (hb.category_kwh.system - cut_sys).max(0.0);
            let rem_disp = (trim_s - cut_sys).min(hb.category_kwh.display);
            hb.category_kwh.display = (hb.category_kwh.display - rem_disp).max(0.0);
            trimmed_backfill = true;
        }
        hb.kwh += add_kwh;
        hb.live_sec = Some(enc.next_live_sec);
        hb.active_sec = (enc.next_live_sec + enc.next_bf_sec).min(3600.0);
        let added_active = (hb.active_sec - prev_hb_active).max(0.0);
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

        day.total_tracked_sec += dt_sec;
        if trimmed_backfill {
            Self::recompute_day_totals(day);
        } else {
            day.kwh += add_kwh;
            day.active_sec += added_active;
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
        }

        let hb_apps = day.hours[hour].apps.get_or_insert_with(HashMap::new);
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
        let mut month_sleep_sec = 0.0_f64;
        let mut month_sleep_kwh = 0.0_f64;
        for (dk, rec) in &self.days {
            if dk >= &cycle.start_date_key && dk <= &cycle.end_date_key {
                month_kwh += rec.kwh;
                month_active_sec += rec.active_sec;
                month_sleep_sec += rec.sleep_sec.unwrap_or(0.0);
                month_sleep_kwh += rec.sleep_kwh.unwrap_or(0.0);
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
        let today_sleep_sec = today_rec.sleep_sec.filter(|v| *v > 0.0);
        let today_sleep_kwh = today_rec.sleep_kwh.filter(|v| *v > 0.0);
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
            cpu_watts: r1(sanitize_comp_w(raw.cpu_watts)),
            cpu_sensor_real: raw.cpu_sensor_real,
            cpu_util_pct: r1(raw.cpu_util_pct),
            cpu_temp_c: r1(raw.cpu_temp_c),
            gpu_watts: r1(sanitize_comp_w(raw.gpu_watts)),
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
            today_sleep_sec,
            today_sleep_kwh,
            month_kwh,
            month_cost_vnd: month_bill.total_vnd,
            month_active_sec,
            month_sleep_sec: if month_sleep_sec > 0.0 {
                Some(month_sleep_sec)
            } else {
                None
            },
            month_sleep_kwh: if month_sleep_kwh > 0.0 {
                Some(month_sleep_kwh)
            } else {
                None
            },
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

    /// Time-weighted average live active wall wattage across recorded live/mixed days
    /// (excluding sleep_kwh to avoid short-wake wattage explosion), used to seed Event Log backfill.
    pub fn historical_live_avg_watts(&self) -> Option<f64> {
        let mut total_active_kwh = 0.0;
        let mut total_sec = 0.0;
        for d in self.days.values() {
            if matches!(d.source.as_deref(), Some("live") | Some("mixed")) && d.active_sec >= 600.0 {
                let act_kwh = active_kwh_of(d.kwh, d.sleep_kwh);
                if act_kwh > 0.0 {
                    let day_avg = (act_kwh * 3_600_000.0) / d.active_sec;
                    if (25.0..=600.0).contains(&day_avg) {
                        total_active_kwh += act_kwh;
                        total_sec += d.active_sec;
                    }
                }
            }
        }
        if total_sec >= 600.0 {
            Some(((total_active_kwh * 3_600_000.0) / total_sec).clamp(45.0, 260.0))
        } else {
            None
        }
    }

    pub fn sleep_power_model_input(&self) -> SleepPowerModelInput {
        let st = &self.settings.sleep_tracking;
        SleepPowerModelInput {
            enabled: st.enabled,
            is_laptop: self.last_is_laptop,
            custom_pc_sleep_watts: st.custom_pc_sleep_watts,
            calibrated_pc_sleep_watts: st.calibrated_pc_sleep_watts,
            external_monitor_count: self.last_external_monitor_count,
            external_monitor_standby_watts: st.external_monitor_standby_watts,
        }
    }

    pub fn last_plug_anchor(&self) -> Option<SmartPlugAnchor> {
        self.last_plug_anchor.clone()
    }

    pub fn last_power_context(&self) -> (bool, bool, Option<f64>) {
        (self.last_is_laptop, self.last_ac_online, self.last_battery_wh)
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

        let sleep_cfg = self.sleep_power_model_input();
        let p_s3_ac = resolve_sleep_wall_power(SleepState::S3, true, &sleep_cfg);
        let p_s0ix_ac = resolve_sleep_wall_power(SleepState::S0ix, true, &sleep_cfg);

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
                let event_on_sec = src_day.hour_active_sec[h].clamp(0.0, 3600.0);
                let (event_sleep_sec, event_sleep_kwh, sleep_disp_ratio) = if sleep_cfg.enabled {
                    let s3_sec = src_day
                        .hour_sleep_s3_ac_sec
                        .get(h)
                        .copied()
                        .unwrap_or(0.0)
                        .clamp(0.0, 3600.0);
                    let s0ix_sec = src_day
                        .hour_sleep_s0ix_ac_sec
                        .get(h)
                        .copied()
                        .unwrap_or(0.0)
                        .clamp(0.0, 3600.0);
                    let batt_sec = src_day
                        .hour_sleep_batt_sec
                        .get(h)
                        .copied()
                        .unwrap_or(0.0)
                        .clamp(0.0, 3600.0);
                    let tot_sleep_sec = (s3_sec + s0ix_sec + batt_sec).min(3600.0);
                    let s3_kwh = (p_s3_ac.total_watts * s3_sec) / 3_600_000.0;
                    let s0ix_kwh = (p_s0ix_ac.total_watts * s0ix_sec) / 3_600_000.0;
                    // On-battery laptop sleep draws 0 W from AC wall (recharge is billed via chg_w / 0.90)
                    let tot_sleep_kwh = s3_kwh + s0ix_kwh;
                    let disp_kwh =
                        (p_s3_ac.display_watts * s3_sec + p_s0ix_ac.display_watts * s0ix_sec)
                            / 3_600_000.0;
                    let d_ratio = if tot_sleep_kwh > 0.0 {
                        (disp_kwh / tot_sleep_kwh).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    (tot_sleep_sec, tot_sleep_kwh, d_ratio)
                } else {
                    (0.0, 0.0, 0.0)
                };

                if event_on_sec <= 0.0 && event_sleep_sec <= 0.0 {
                    continue;
                }

                let hb = &mut day.hours[h];
                let live_sec = hb.live_sec.unwrap_or(0.0);
                let prev_bf = hb.backfilled_sec.unwrap_or(0.0);
                let prev_sleep_sec = hb.sleep_sec.unwrap_or(0.0);
                let prev_sleep_kwh = hb.sleep_kwh.unwrap_or(0.0);

                let rec = reconcile_hour_bucket_sleep_and_active(
                    live_sec,
                    prev_bf,
                    prev_sleep_sec,
                    prev_sleep_kwh,
                    event_on_sec,
                    event_sleep_sec,
                    event_sleep_kwh,
                );

                if rec.delta_sleep_sec > 0.0 {
                    hb.sleep_sec = Some(rec.next_sleep_sec);
                    hb.sleep_kwh = Some(rec.next_sleep_kwh);
                    if rec.delta_sleep_kwh > 0.0 {
                        hb.kwh += rec.delta_sleep_kwh;
                        let sleep_cat =
                            split_sleep_category_kwh(rec.delta_sleep_kwh, sleep_disp_ratio, 1.0);
                        // compute == 0, peripheral == 0 -> zero leakage into SRUM app pool
                        hb.category_kwh.display += sleep_cat.display;
                        hb.category_kwh.system += sleep_cat.system;
                    }
                    if hb.source.is_none() {
                        hb.source = Some("windows-eventlog".into());
                    } else if hb.source.as_deref() == Some("live") {
                        hb.source = Some("mixed".into());
                    }
                    touched = true;
                }

                if rec.delta_bf_sec > 0.0 {
                    let hour_factor = if h >= 20 || h <= 1 {
                        1.08
                    } else if (13..=18).contains(&h) {
                        1.0
                    } else {
                        0.92
                    };
                    let est_w = wall_w * hour_factor;
                    let add_kwh = (est_w * rec.delta_bf_sec) / 3_600_000.0;
                    let add_samples = rec.delta_bf_sec.round().max(1.0) as u64;

                    hb.kwh += add_kwh;
                    hb.active_sec = (live_sec + rec.next_bf_sec).min(3600.0);
                    hb.backfilled_sec = Some(rec.next_bf_sec);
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
            message: if payload.sleep_session_count > 0 && sleep_cfg.enabled {
                format!(
                    "Đã đồng bộ {} ngày ({} phiên bật máy, {} phiên ngủ) từ Windows Event Log & Task Manager",
                    payload.days.len(),
                    payload.session_count,
                    payload.sleep_session_count
                )
            } else {
                format!(
                    "Đã đồng bộ {} ngày ({} phiên bật máy) từ Windows Event Log & Task Manager",
                    payload.days.len(),
                    payload.session_count
                )
            },
        };
        self.task_manager_sync = Some(status.clone());
        self.dirty_meta = true;
        self.flush();
        status
    }

    /// Reconciles a live wake-up gap after OS resume using:
    /// 1. Event Log verified sleep intervals (`apply_windows_backfill`),
    /// 2. Optional Smart Plug cumulative kWh counter delta + EWMA calibration,
    /// 3. Optional Laptop sleep-completed AC battery recharge `(E_bw - E_bs) / (1000 * 0.88)`.
    /// Returns `true` if settings (e.g. calibrated sleep watts) were updated.
    pub fn reconcile_wake_gap(
        &mut self,
        payload: &WindowsBackfillPayload,
        wall_watts: f64,
        cat_watts: &CategoryWatts,
        pre_sleep_anchor: Option<SmartPlugAnchor>,
        post_wake_plug: Option<&SmartPlugLiveStatus>,
        pre_sleep_ac: bool,
        post_wake_ac: bool,
        pre_sleep_batt_wh: Option<f64>,
        post_wake_batt_wh: Option<f64>,
    ) -> bool {
        self.apply_windows_backfill(payload, wall_watts, cat_watts);
        if !self.settings.sleep_tracking.enabled {
            return false;
        }

        let Some(last_iv) = payload.sleep_intervals.last().copied() else {
            return false;
        };
        if last_iv.end_ms <= self.last_reconciled_wake_end_ms {
            return false;
        }
        let dt_sec = ((last_iv.end_ms - last_iv.start_ms) as f64 / 1000.0).max(0.0);
        if dt_sec < 30.0 {
            return false;
        }

        let sleep_cfg = self.sleep_power_model_input();
        let model_w = resolve_sleep_wall_power(last_iv.state, last_iv.ac_online, &sleep_cfg);
        let model_kwh = (model_w.total_watts * dt_sec) / 3_600_000.0;

        let mut adjust_kwh = 0.0_f64;
        let mut used_plug = false;
        let mut settings_updated = false;

        // A. Smart Plug cumulative counter reconciliation + EWMA auto-calibration
        if let (Some(anchor), Some(plug)) = (pre_sleep_anchor, post_wake_plug) {
            if plug.enabled && plug.connected {
                if let (Some(c1_kwh), Some(plug_ts)) = (plug.energy_kwh, plug.last_updated_ts) {
                    let start_skew = (last_iv.start_ms - anchor.ts_ms).abs();
                    let end_skew = (plug_ts - last_iv.end_ms).abs();
                    if start_skew <= 180_000 && end_skew <= 180_000 {
                        let dt_wake = Local
                            .timestamp_millis_opt(plug_ts)
                            .earliest()
                            .unwrap_or_else(Local::now);
                        let wake_date = dt_wake.format("%Y-%m-%d").to_string();
                        let wake_month = dt_wake.format("%Y-%m").to_string();
                        let dt_post_midnight_sec = (dt_wake.hour() as f64) * 3600.0
                            + (dt_wake.minute() as f64) * 60.0
                            + (dt_wake.second() as f64);
                        let kind = if anchor.counter_kind == "daily" {
                            PlugCounterKind::DailyResetKwh
                        } else {
                            PlugCounterKind::LifetimeKwh
                        };

                        let gap_out = reconcile_smart_plug_sleep_gap(&SmartPlugSleepGapInput {
                            counter_kind: kind,
                            c0_kwh: anchor.energy_kwh,
                            c1_kwh,
                            same_local_day: anchor.local_date == wake_date,
                            same_local_month: anchor.local_month == wake_month,
                            month0_kwh: anchor.month_energy_kwh,
                            month1_kwh: plug.month_energy_kwh,
                            dt_sec,
                            dt_post_midnight_sec,
                            other_strip_watts: self.settings.sleep_tracking.other_strip_watts,
                            model_total_sleep_watts: model_w.total_watts,
                            ext_display_standby_watts: model_w.display_watts,
                            is_laptop: self.last_is_laptop,
                            sleep_state: last_iv.state,
                            prev_calibrated_pc_watts: self
                                .settings
                                .sleep_tracking
                                .calibrated_pc_sleep_watts,
                        });

                        if gap_out.used_plug_counter {
                            used_plug = true;
                            adjust_kwh = gap_out.sleep_kwh - model_kwh;
                            if gap_out.updated_calibrated_pc_watts
                                != self.settings.sleep_tracking.calibrated_pc_sleep_watts
                            {
                                self.settings.sleep_tracking.calibrated_pc_sleep_watts =
                                    gap_out.updated_calibrated_pc_watts;
                                self.save_settings();
                                settings_updated = true;
                            }
                        }
                    }
                }
            }
        }

        // B. Laptop plugged-in battery recharge completed while asleep (when no smart plug override)
        if !used_plug && self.last_is_laptop && post_wake_ac {
            if let (Some(b0), Some(b1)) = (pre_sleep_batt_wh, post_wake_batt_wh) {
                if b0.is_finite() && b1.is_finite() && b1 > b0 + 0.2 {
                    let recharge_kwh = (b1 - b0) / (1000.0 * LAPTOP_CHARGER_EFFICIENCY);
                    if pre_sleep_ac || post_wake_ac {
                        adjust_kwh += recharge_kwh;
                    }
                }
            }
        }

        if adjust_kwh.abs() > 1e-7 {
            let now = Local::now();
            let mut cursor = last_iv.start_ms;
            let mut touched_dates: HashSet<String> = HashSet::new();
            while cursor < last_iv.end_ms {
                let dt = Local
                    .timestamp_millis_opt(cursor)
                    .earliest()
                    .unwrap_or(now);
                let sec_past_hour = (dt.minute() as i64) * 60 + (dt.second() as i64);
                let ms_past_hour = sec_past_hour * 1000 + (dt.timestamp_subsec_millis() as i64);
                let next_hour_ms = cursor + (3_600_000 - ms_past_hour).clamp(1, 3_600_000);
                let slice_end = last_iv.end_ms.min(next_hour_ms);
                let slice_sec = ((slice_end - cursor) as f64 / 1000.0).max(0.0);
                let weight = (slice_sec / dt_sec).clamp(0.0, 1.0);
                let slice_delta = adjust_kwh * weight;

                let date_key = dt.format("%Y-%m-%d").to_string();
                let h = dt.hour().min(23) as usize;
                let day = self
                    .days
                    .entry(date_key.clone())
                    .or_insert_with(|| create_empty_day(&date_key));
                let hb = &mut day.hours[h];
                let prev_s = hb.sleep_kwh.unwrap_or(0.0);
                let next_s = (prev_s + slice_delta).max(0.0);
                let applied = next_s - prev_s;
                hb.sleep_kwh = Some(next_s);
                hb.kwh = (hb.kwh + applied).max(0.0);
                hb.category_kwh.system = (hb.category_kwh.system + applied).max(0.0);
                touched_dates.insert(date_key);
                cursor = slice_end;
            }
            for dk in touched_dates {
                if let Some(day) = self.days.get_mut(&dk) {
                    Self::recompute_day_totals(day);
                    self.dirty_days.insert(dk, true);
                }
            }
        }

        self.last_reconciled_wake_end_ms = last_iv.end_ms;
        self.dirty_meta = true;
        self.flush();
        settings_updated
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

            // 1. Populate hourly apps first with strict per-hour <= 3600s caps & dimensionally separated pools
            let mut capped_day_fg: HashMap<String, f64> = HashMap::new();
            let mut capped_day_bg: HashMap<String, f64> = HashMap::new();
            for h in 0..24u32 {
                if let Some(h_map) = by_day_hour.get(&(date_key.clone(), h)) {
                    let hb = &mut day.hours[h as usize];
                    let hb_apps = hb.apps.get_or_insert_with(HashMap::new);
                    let h_pool = hb.category_kwh.compute.max(0.005);
                    let h_real_kwh: f64 = h_map
                        .values()
                        .filter(|a| parsed.has_energy_mj && a.2 > 0.0)
                        .map(|a| a.2)
                        .sum();
                    let h_rem_pool = (h_pool - h_real_kwh).max(0.0);
                    let h_time_weight_sum: f64 = h_map
                        .values()
                        .filter(|a| !(parsed.has_energy_mj && a.2 > 0.0))
                        .map(|a| a.4 + 30.0)
                        .sum::<f64>()
                        .max(1.0);
                    let hour_cap_sec = if hb.active_sec > 0.0 {
                        hb.active_sec.max(300.0).min(3600.0)
                    } else {
                        3600.0
                    };

                    for (ak, info) in h_map {
                        let raw_fg = if info.4 > 0.0 {
                            info.4
                        } else {
                            info.5 as f64 * 300.0
                        };
                        let fg = raw_fg.clamp(0.0, hour_cap_sec);
                        let bg = (info.6 as f64 * 180.0 - fg).clamp(0.0, (3600.0 - fg).max(0.0));
                        *capped_day_fg.entry(ak.clone()).or_insert(0.0) += fg;
                        *capped_day_bg.entry(ak.clone()).or_insert(0.0) += bg;

                        if matches!(
                            hb_apps.get(ak).and_then(|e| e.source.as_deref()),
                            Some("live") | Some("mixed")
                        ) {
                            continue;
                        }
                        let akwh = if parsed.has_energy_mj && info.2 > 0.0 {
                            info.2
                        } else {
                            h_rem_pool * ((info.4 + 30.0) / h_time_weight_sum)
                        };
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
                                // Windows SRUM E3 reports CPU/Disk/Net/Display, not discrete GPU energy.
                                cpu_kwh: if info.3 > 0.0 { info.3 } else { akwh },
                                gpu_kwh: 0.0,
                                category: info.7.clone(),
                                source: Some("srum-taskmgr".into()),
                            },
                        );
                    }
                }
            }

            // 2. Populate daily apps using capped hourly durations & dimensionally clean kWh pool
            let day_compute_pool = if day.category_kwh.compute > 0.005 {
                day.category_kwh.compute
            } else {
                ((wall_watts.max(45.0) * 0.4 * day.active_sec.max(3600.0)) / 3_600_000.0).max(0.05)
            };
            let day_real_kwh: f64 = apps_map
                .values()
                .filter(|a| parsed.has_energy_mj && a.2 > 0.0)
                .map(|a| a.2)
                .sum();
            let day_rem_pool = (day_compute_pool - day_real_kwh).max(0.0);
            let day_time_weight_sum: f64 = apps_map
                .values()
                .filter(|a| !(parsed.has_energy_mj && a.2 > 0.0))
                .map(|a| a.4 + a.6 as f64 * 30.0)
                .sum::<f64>()
                .max(1.0);
            let day_cap_sec = if day.active_sec > 0.0 {
                day.active_sec.max(3600.0).min(86_400.0)
            } else {
                86_400.0
            };

            for (app_key, info) in apps_map {
                if date_key == &today_key
                    && matches!(
                        day.apps.get(app_key).and_then(|e| e.source.as_deref()),
                        Some("live") | Some("mixed")
                    )
                {
                    continue;
                }
                let app_kwh = if parsed.has_energy_mj && info.2 > 0.0 {
                    info.2
                } else {
                    day_rem_pool * ((info.4 + info.6 as f64 * 30.0) / day_time_weight_sum)
                };
                let raw_fg = capped_day_fg.get(app_key).copied().unwrap_or_else(|| {
                    if info.4 > 0.0 {
                        info.4
                    } else {
                        info.5 as f64 * 300.0
                    }
                });
                let fg_sec = raw_fg.clamp(0.0, day_cap_sec);
                let raw_bg = capped_day_bg
                    .get(app_key)
                    .copied()
                    .unwrap_or_else(|| (info.6 as f64 * 180.0 - fg_sec).max(0.0));
                let bg_sec = raw_bg.clamp(0.0, (86_400.0 - fg_sec).max(0.0));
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
                        sum_watts: 0.0,
                        samples: 0,
                        cpu_kwh: if info.3 > 0.0 { info.3 } else { app_kwh },
                        gpu_kwh: 0.0,
                        category: info.7.clone(),
                        source: Some("srum-taskmgr".into()),
                    },
                );
                total_apps += 1;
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
        let mut sleep_sec = 0.0;
        let mut sleep_kwh = 0.0;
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
            sleep_sec += h.sleep_sec.unwrap_or(0.0);
            sleep_kwh += h.sleep_kwh.unwrap_or(0.0);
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
        day.sleep_sec = if sleep_sec > 0.0 {
            Some(sleep_sec)
        } else {
            None
        };
        day.sleep_kwh = if sleep_kwh > 0.0 {
            Some(sleep_kwh)
        } else {
            None
        };
        day.total_tracked_sec = day.total_tracked_sec.max(active_sec + sleep_sec);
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
        // Group days by billing cycle so progressive EVN tiers use each cycle's true effective rate
        // and daily Cost_VND rows sum consistently to each billing cycle's bill.
        let mut cycle_kwh_map: HashMap<String, f64> = HashMap::new();
        for (date, d) in &self.days {
            if let Ok(nd) = NaiveDate::parse_from_str(date, "%Y-%m-%d") {
                let cycle = get_billing_cycle_for_date(nd, self.settings.billing_start_day);
                *cycle_kwh_map.entry(cycle.start_date_key).or_insert(0.0) += d.kwh;
            }
        }
        let mut cycle_rate_map: HashMap<String, f64> = HashMap::new();
        for (ck, total_kwh) in &cycle_kwh_map {
            let bill = calculate_pc_electricity_cost(*total_kwh, &self.settings);
            let rate = if *total_kwh > 0.01 {
                bill.effective_rate_vnd_per_kwh
            } else {
                get_marginal_rate_vnd_per_kwh(*total_kwh, &self.settings)
            };
            cycle_rate_map.insert(ck.clone(), rate);
        }

        let mut lines = vec![
            "Date,kWh,Cost_VND,ActiveHours,AvgWatts,PeakWatts,Saved_kWh,SleepHours,Sleep_kWh,Source"
                .to_string(),
        ];
        for (date, d) in &self.days {
            let avg_w = active_avg_watts(d.kwh, d.sleep_kwh, d.active_sec).unwrap_or_else(|| {
                if d.samples > 0 {
                    d.sum_watts / d.samples as f64
                } else {
                    0.0
                }
            });
            let cost_vnd = NaiveDate::parse_from_str(date, "%Y-%m-%d")
                .ok()
                .and_then(|nd| {
                    let c = get_billing_cycle_for_date(nd, self.settings.billing_start_day);
                    cycle_rate_map.get(&c.start_date_key).copied()
                })
                .map(|rate| kwh_to_vnd(d.kwh, rate))
                .unwrap_or_else(|| calculate_pc_electricity_cost(d.kwh, &self.settings).total_vnd);
            lines.push(format!(
                "{},{:.4},{:.0},{:.2},{:.1},{:.1},{:.4},{:.2},{:.4},{}",
                date,
                d.kwh,
                cost_vnd,
                d.active_sec / 3600.0,
                avg_w,
                d.peak_watts,
                d.saved_kwh.unwrap_or(0.0),
                d.sleep_sec.unwrap_or(0.0) / 3600.0,
                d.sleep_kwh.unwrap_or(0.0),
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
        self.last_plug_anchor = None;
        self.last_reconciled_wake_end_ms = 0;
        self.dirty_days.clear();
        let _ = self.conn.execute("DELETE FROM days", []);
        let _ = self.conn.execute(
            "DELETE FROM meta WHERE k IN ('baseline_profile', 'task_manager_sync', 'backfilled_session_start_ms', 'smart_plug_anchor', 'last_reconciled_wake_end_ms')",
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
                if let Some(ref anchor) = self.last_plug_anchor {
                    if let Ok(s) = serde_json::to_string(anchor) {
                        let _ = tx.execute(
                            "INSERT INTO meta (k, v) VALUES ('smart_plug_anchor', ?1) ON CONFLICT(k) DO UPDATE SET v = excluded.v",
                            params![s],
                        );
                    }
                }
                let _ = tx.execute(
                    "INSERT INTO meta (k, v) VALUES ('last_reconciled_wake_end_ms', ?1) ON CONFLICT(k) DO UPDATE SET v = excluded.v",
                    params![self.last_reconciled_wake_end_ms.to_string()],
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
            remaining_wh: None,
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
            remaining_wh: None,
        });
        tick_ac.components[0].watts = 13.2; // 13.2 + 4.8 (eDP) + 18.0 (charge) = 36.0W DC
        let snap_ac = store.record_tick(&tick_ac, None);
        assert!((snap_ac.wall_watts - 40.0).abs() < 0.2);
        assert!((snap_ac.psu_efficiency - 0.90).abs() < 0.01);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn fresh_install_starts_unset_and_employee_mode_blocks_ipc_tariff_and_mode_tampering() {
        struct MockTokenBackend;
        impl SecretBackend for MockTokenBackend {
            fn seal(&self, _account: &str, plaintext: &str) -> Result<String, String> {
                Ok(format!(
                    "dpapi:v1:{}",
                    base64::Engine::encode(
                        &base64::engine::general_purpose::STANDARD,
                        plaintext.as_bytes()
                    )
                ))
            }
            fn unseal(&self, _account: &str, stored: &str) -> Result<String, String> {
                let b64 = stored
                    .strip_prefix("dpapi:v1:")
                    .ok_or_else(|| "bad".to_string())?;
                let bytes = base64::Engine::decode(
                    &base64::engine::general_purpose::STANDARD,
                    b64,
                )
                .map_err(|e| e.to_string())?;
                String::from_utf8(bytes).map_err(|e| e.to_string())
            }
            fn delete_ref(&self, _stored_ref: &str) -> Result<(), String> {
                Ok(())
            }
        }

        let tmp = std::env::temp_dir().join(format!(
            "wattpulse-ent-lock-test-{}",
            Local::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let mut store = EnergyStore::open_with_backend(&tmp, &MockTokenBackend).unwrap();
        assert_eq!(store.settings().enterprise.app_mode, "unset");

        // Enroll into locked enterprise_employee mode
        store.settings_mut().enterprise.app_mode = "enterprise_employee".into();
        store.settings_mut().enterprise.org_name = "Acme Corp".into();
        store.settings_mut().enterprise.policy.lock_employee_settings = true;
        store.settings_mut().tariff_mode = "fixed".into();
        store.settings_mut().fixed_rate_vnd = 4000.0;
        store.settings_mut().vat_percent = 10.0;
        store
            .set_enterprise_device_token_with_backend(&MockTokenBackend, "wp_dev_secret_token")
            .expect("set token");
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
            store.enterprise_device_token_with_backend(&MockTokenBackend).as_deref(),
            Some("wp_dev_secret_token")
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn record_tick_rejects_nvml_megawatt_spike_and_keeps_category_sum_equal_wall_watts() {
        let tmp = std::env::temp_dir().join(format!(
            "wattpulse-spike-guard-test-{}",
            Local::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let mut store = EnergyStore::open(&tmp).unwrap();

        let mut tick = RawSensorTick::default();
        tick.ts = 1_766_800_000_000;
        tick.cpu_watts = 30.0;
        tick.gpu_watts = 1_422_000.0; // Corrupted NVML counter glitch
        tick.components = vec![
            HardwareComponent {
                id: "cpu-0".into(),
                name: "CPU".into(),
                category: "compute".into(),
                sub_type: "cpu".into(),
                watts: 30.0,
                ..Default::default()
            },
            HardwareComponent {
                id: "gpu-0".into(),
                name: "GPU".into(),
                category: "compute".into(),
                sub_type: "gpu".into(),
                watts: 1_422_000.0,
                ..Default::default()
            },
            HardwareComponent {
                id: "display-0".into(),
                name: "Monitor".into(),
                category: "display".into(),
                sub_type: "monitor".into(),
                connection_type: "DisplayPort (AC)".into(),
                watts: 48.0,
                ..Default::default()
            },
            HardwareComponent {
                id: "bt-mouse".into(),
                name: "Bluetooth Mouse".into(),
                category: "peripheral".into(),
                sub_type: "mouse".into(),
                connection_type: "Bluetooth".into(),
                watts: 2.5,
                ..Default::default()
            },
        ];

        // 1. Normal tick: megawatt GPU glitch discarded, Bluetooth peripheral excluded from AC wall categories
        let snap = store.record_tick_with_options(&tick, None, false);
        assert!(snap.wall_watts < 150.0, "spike leaked into wall_watts: {}", snap.wall_watts);
        assert_eq!(snap.gpu_watts, 0.0);
        assert_eq!(snap.category_watts.peripheral, 0.0);
        let cat_sum = snap.category_watts.compute
            + snap.category_watts.display
            + snap.category_watts.peripheral
            + snap.category_watts.system;
        assert!((cat_sum - snap.wall_watts).abs() < 0.5, "cat_sum={cat_sum} != wall={}", snap.wall_watts);

        // 2. Monitor-off by saver drops external monitor to <= 0.5 W standby
        tick.ts += 1500;
        let snap_off = store.record_tick_with_options(&tick, None, true);
        assert!(snap_off.display_watts <= 0.5, "expected standby display <= 0.5W, got {}", snap_off.display_watts);
        assert!(snap_off.wall_watts < snap.wall_watts - 40.0);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn apply_srum_records_caps_foreground_seconds_and_splits_energy_pools_cleanly() {
        let tmp = std::env::temp_dir().join(format!(
            "wattpulse-srum-cap-test-{}",
            Local::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let mut store = EnergyStore::open(&tmp).unwrap();

        // Simulate 400 E3 rows in 1 day without FaceTime (previously summed to 400 * 300s = 120,000s > 24h!)
        let mut records = Vec::new();
        for i in 0..400u32 {
            records.push(crate::srum::SrumAppHourRecord {
                date: "2026-12-20".into(),
                hour: i % 24,
                app_key: "windows-system".into(),
                name: "Windows System".into(),
                exe_name: "System".into(),
                energy_kwh: 0.0005,
                cpu_energy_kwh: 0.0004,
                active_sec: 300.0,
                is_foreground: true,
                category: Some("system".into()),
            });
        }
        // Plus one app without energy_mj in the same day to test dimensional pool split
        records.push(crate::srum::SrumAppHourRecord {
            date: "2026-12-20".into(),
            hour: 10,
            app_key: "chrome".into(),
            name: "Google Chrome".into(),
            exe_name: "chrome.exe".into(),
            energy_kwh: 0.0,
            cpu_energy_kwh: 0.0,
            active_sec: 1200.0,
            is_foreground: true,
            category: Some("browser".into()),
        });

        let parsed = SrumParseResult {
            records,
            row_count: 401,
            has_energy_mj: true,
        };
        store.apply_srum_records(&parsed, 120.0);

        let day = store.days.get("2026-12-20").unwrap();
        let sys = day.apps.get("windows-system").unwrap();
        assert!(
            sys.foreground_sec <= 86_400.0,
            "foreground_sec exceeded 24h: {}",
            sys.foreground_sec
        );
        assert_eq!(sys.gpu_kwh, 0.0);
        assert_eq!(sys.samples, 0);
        for hb in &day.hours {
            if let Some(ref map) = hb.apps {
                if let Some(ha) = map.get("windows-system") {
                    assert!(ha.foreground_sec <= 3600.0, "hour fg exceeded 3600s: {}", ha.foreground_sec);
                }
            }
        }

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn sleep_backfill_and_smart_plug_wake_reconciliation_are_idempotent_and_isolated() {
        let tmp = std::env::temp_dir().join(format!(
            "wattpulse-sleep-e2e-test-{}",
            Local::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let mut store = EnergyStore::open(&tmp).unwrap();

        // Build a synthetic 2h S3 AC sleep interval spanning 02:00..04:00 local time
        let day_date = NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
        let start_dt = Local
            .from_local_datetime(&day_date.and_hms_opt(2, 0, 0).unwrap())
            .earliest()
            .unwrap();
        let end_dt = Local
            .from_local_datetime(&day_date.and_hms_opt(4, 0, 0).unwrap())
            .earliest()
            .unwrap();

        let mut s3_hours = vec![0.0; 24];
        s3_hours[2] = 3600.0;
        s3_hours[3] = 3600.0;
        let payload = WindowsBackfillPayload {
            generated_at: end_dt.timestamp_millis(),
            session_count: 1,
            sleep_session_count: 1,
            days: vec![crate::srum::WindowsBackfillDay {
                date: "2026-12-22".into(),
                hour_active_sec: vec![0.0; 24],
                hour_sleep_s3_ac_sec: s3_hours,
                hour_sleep_s0ix_ac_sec: vec![0.0; 24],
                hour_sleep_batt_sec: vec![0.0; 24],
            }],
            sleep_intervals: vec![crate::srum::WindowsSleepInterval {
                start_ms: start_dt.timestamp_millis(),
                end_ms: end_dt.timestamp_millis(),
                state: SleepState::S3,
                ac_online: true,
            }],
            app_icons: HashMap::new(),
        };

        let cat = CategoryWatts::default();
        // Desktop default: 3.5 W PC + 1 monitor * 0.5 W = 4.0 W -> 2h = 0.008 kWh
        store.apply_windows_backfill(&payload, 100.0, &cat);
        let d1 = store.days.get("2026-12-22").unwrap();
        assert!((d1.sleep_sec.unwrap() - 7200.0).abs() < 1e-6);
        assert!((d1.sleep_kwh.unwrap() - 0.008).abs() < 1e-9);
        assert!((d1.kwh - 0.008).abs() < 1e-9);
        assert_eq!(d1.active_sec, 0.0);
        assert_eq!(d1.category_kwh.compute, 0.0);
        assert!((d1.category_kwh.display + d1.category_kwh.system - 0.008).abs() < 1e-12);

        // Re-applying identical backfill must be strictly idempotent (zero double count!)
        store.apply_windows_backfill(&payload, 100.0, &cat);
        let d2 = store.days.get("2026-12-22").unwrap();
        assert!((d2.kwh - 0.008).abs() < 1e-9);

        // Now reconcile with a Smart Plug lifetime counter measuring 0.010 kWh over the same 2h (5.0 W total -> 4.5 W PC)
        let anchor = SmartPlugAnchor {
            ts_ms: start_dt.timestamp_millis(),
            energy_kwh: 50.0,
            counter_kind: "lifetime".into(),
            month_energy_kwh: None,
            local_date: "2026-12-22".into(),
            local_month: "2026-12".into(),
        };
        let post_plug = SmartPlugLiveStatus {
            enabled: true,
            connected: true,
            provider_label: "Shelly LAN".into(),
            wall_watts: Some(120.0),
            energy_kwh: Some(50.010),
            energy_counter_kind: Some("lifetime".into()),
            last_updated_ts: Some(end_dt.timestamp_millis()),
            ..Default::default()
        };
        let updated_settings = store.reconcile_wake_gap(
            &payload,
            100.0,
            &cat,
            Some(anchor.clone()),
            Some(&post_plug),
            true,
            true,
            None,
            None,
        );
        assert!(updated_settings);
        assert_eq!(store.settings().sleep_tracking.calibrated_pc_sleep_watts, Some(4.5));
        let d3 = store.days.get("2026-12-22").unwrap();
        assert!((d3.sleep_kwh.unwrap() - 0.010).abs() < 1e-9);
        assert!((d3.kwh - 0.010).abs() < 1e-9);

        // Calling reconcile_wake_gap again for the same interval must be a no-op
        let updated_again = store.reconcile_wake_gap(
            &payload,
            100.0,
            &cat,
            Some(anchor),
            Some(&post_plug),
            true,
            true,
            None,
            None,
        );
        assert!(!updated_again);
        assert!((store.days.get("2026-12-22").unwrap().kwh - 0.010).abs() < 1e-9);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn legacy_plaintext_secrets_migrate_to_os_store_and_fail_closed_when_keyring_fails() {
        struct MockSealBackend;
        impl SecretBackend for MockSealBackend {
            fn seal(&self, _account: &str, plaintext: &str) -> Result<String, String> {
                Ok(format!("dpapi:v1:{}", base64::Engine::encode(&base64::engine::general_purpose::STANDARD, plaintext.as_bytes())))
            }
            fn unseal(&self, _account: &str, stored: &str) -> Result<String, String> {
                let b64 = stored.strip_prefix("dpapi:v1:").ok_or_else(|| "bad".to_string())?;
                let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b64).map_err(|e| e.to_string())?;
                String::from_utf8(bytes).map_err(|e| e.to_string())
            }
            fn delete_ref(&self, _stored_ref: &str) -> Result<(), String> {
                Ok(())
            }
        }
        struct FailingKeyring;
        impl SecretBackend for FailingKeyring {
            fn seal(&self, _account: &str, _plaintext: &str) -> Result<String, String> {
                Err("keyring unavailable".into())
            }
            fn unseal(&self, _account: &str, _stored: &str) -> Result<String, String> {
                Err("keyring unavailable".into())
            }
            fn delete_ref(&self, _stored_ref: &str) -> Result<(), String> {
                Err("keyring unavailable".into())
            }
        }

        let tmp = std::env::temp_dir().join("wattpulse_test_secret_migration");
        let _ = fs::remove_dir_all(&tmp);
        let mut store = EnergyStore::open(&tmp).expect("open temp store");

        // Seed legacy plaintext token & plaintext smart_plug.password in settings JSON
        store.write_meta("enterprise_device_token", "wp_dev_legacy_plain");
        store.settings.smart_plug.password = Some("plug_legacy_pw".into());
        let raw_settings_json = serde_json::to_string(&store.settings).unwrap();
        store.write_meta("settings", &raw_settings_json);

        // Failing keyring MUST fail closed: does not return plaintext token or keep plaintext password active
        assert!(store.migrate_legacy_secrets_with_backend(&FailingKeyring).is_err());
        assert!(store.enterprise_device_token_with_backend(&FailingKeyring).is_none());
        assert!(store.settings.smart_plug.password.is_none());
        assert!(store.smart_plug_secret_error().is_some());
        assert!(store.has_smart_plug_secret());

        // Unrelated save_settings after failed migration MUST NOT drop legacy plaintext on disk
        store.settings.theme = "light".into();
        store.save_settings_checked().expect("unrelated save");
        let after_unrelated = store.read_meta("settings").unwrap();
        assert!(after_unrelated.contains("plug_legacy_pw"));

        // Simulated restart with deterministic backend (open_with_backend runs migration automatically)
        drop(store);
        let mut restarted = EnergyStore::open_with_backend(&tmp, &MockSealBackend).expect("reopen");
        assert_eq!(
            restarted
                .enterprise_device_token_with_backend(&MockSealBackend)
                .as_deref(),
            Some("wp_dev_legacy_plain")
        );
        let persisted_tok = restarted.read_meta("enterprise_device_token").unwrap();
        assert!(is_sealed_blob(&persisted_tok));
        assert!(!persisted_tok.contains("wp_dev_legacy_plain"));

        let persisted_settings = restarted.read_meta("settings").unwrap();
        assert!(!persisted_settings.contains("plug_legacy_pw"));
        assert_eq!(restarted.settings.smart_plug.password.as_deref(), Some("plug_legacy_pw"));

        // Failed replacement MUST roll back and NOT overwrite old secret or reactivate stale secret
        let mut fail_patch = serde_json::json!({
            "smartPlug": { "host": "https://other.local", "password": "new_pw_should_fail" }
        });
        assert!(restarted
            .update_settings_from_value_with_backend(&FailingKeyring, &mut fail_patch)
            .is_err());
        assert_eq!(restarted.settings.smart_plug.password.as_deref(), Some("plug_legacy_pw"));
        assert_ne!(restarted.settings.smart_plug.host, "https://other.local");

        // Endpoint-changing patch (host, path case, username case, port) WITHOUT new password MUST fail closed
        // Set up a valid bound endpoint first
        let mut setup_ep = serde_json::json!({
            "smartPlug": {
                "enabled": true,
                "provider": "generic-http",
                "host": "https://plug1.local/Api/Power",
                "port": 443,
                "username": "Admin",
                "password": "bound_pw"
            }
        });
        restarted
            .update_settings_from_value_with_backend(&MockSealBackend, &mut setup_ep)
            .expect("setup bound endpoint");
        for bad_ep in [
            serde_json::json!({ "smartPlug": { "host": "https://plug2.local/Api/Power" } }),
            serde_json::json!({ "smartPlug": { "host": "https://plug1.local/api/power" } }),
            serde_json::json!({ "smartPlug": { "username": "admin" } }),
            serde_json::json!({ "smartPlug": { "port": 8443 } }),
            serde_json::json!({ "smartPlug": { "provider": "shelly" } }),
        ] {
            let mut p = bad_ep;
            assert!(restarted
                .update_settings_from_value_with_backend(&MockSealBackend, &mut p)
                .is_err());
            assert_eq!(restarted.settings.smart_plug.host, "https://plug1.local/Api/Power");
            assert_eq!(restarted.settings.smart_plug.username.as_deref(), Some("Admin"));
            assert_eq!(restarted.settings.smart_plug.password.as_deref(), Some("bound_pw"));
        }

        // Atomic enrollment rollback if settings write fails: external keyring entry MUST be rolled back too
        struct MockExternalKeyring(std::sync::Mutex<HashMap<String, String>>);
        impl SecretBackend for MockExternalKeyring {
            fn seal(&self, account: &str, plaintext: &str) -> Result<String, String> {
                let r = crate::secret_store::generate_immutable_ref(account);
                self.0.lock().unwrap().insert(r.clone(), plaintext.to_string());
                Ok(r)
            }
            fn unseal(&self, account: &str, stored: &str) -> Result<String, String> {
                let prefix = format!("{} {}:", crate::secret_store::KEYRING_REF_PREFIX, account).replace(' ', "");
                if !stored.starts_with(&prefix) {
                    return Err("wrong account".into());
                }
                self.0.lock().unwrap().get(stored).cloned().ok_or_else(|| "missing".into())
            }
            fn delete_ref(&self, stored_ref: &str) -> Result<(), String> {
                self.0.lock().unwrap().remove(stored_ref);
                Ok(())
            }
        }

        let ext = MockExternalKeyring(std::sync::Mutex::new(HashMap::new()));
        restarted
            .set_enterprise_device_token_with_backend(&ext, "wp_dev_prior_live")
            .expect("seed prior external token");
        assert_eq!(ext.0.lock().unwrap().len(), 1);

        restarted
            .conn
            .execute_batch(
                "CREATE TEMP TRIGGER block_settings_upd BEFORE UPDATE ON meta WHEN NEW.k = 'settings' BEGIN SELECT RAISE(ABORT, 'settings_write_fail'); END;",
            )
            .unwrap();
        assert!(restarted
            .commit_enterprise_enrollment_with_backend(&ext, "wp_dev_atomic_new", |s| {
                s.enterprise.app_mode = "enterprise_employee".into();
            })
            .is_err());
        restarted.conn.execute_batch("DROP TRIGGER block_settings_upd;").unwrap();
        assert_ne!(restarted.settings.enterprise.app_mode, "enterprise_employee");
        // Prior external keyring entry MUST remain intact and orphaned new entry must be deleted!
        assert_eq!(ext.0.lock().unwrap().len(), 1);
        assert_eq!(
            restarted.enterprise_device_token_with_backend(&ext).as_deref(),
            Some("wp_dev_prior_live")
        );

        // SQLite write error (locked/trigger fail) MUST fail closed & leave old state intact
        restarted
            .conn
            .execute_batch(
                "CREATE TEMP TRIGGER block_meta_del BEFORE DELETE ON meta BEGIN SELECT RAISE(ABORT, 'locked'); END;",
            )
            .unwrap();
        assert!(restarted
            .enterprise_local_opt_out_with_backend(&MockSealBackend)
            .is_err());
        restarted.conn.execute_batch("DROP TRIGGER block_meta_del;").unwrap();

        // Successful local opt-out bumps enterprise_generation and clears token
        let gen_before = restarted.enterprise_generation();
        restarted.settings.enterprise.app_mode = "enterprise_employee".into();
        restarted
            .enterprise_local_opt_out_with_backend(&MockSealBackend)
            .expect("opt-out succeeds");
        assert_eq!(restarted.settings.enterprise.app_mode, "personal");
        assert!(restarted.enterprise_device_token_with_backend(&MockSealBackend).is_none());
        assert!(restarted.enterprise_generation() > gen_before);

        let _ = fs::remove_dir_all(&tmp);
    }
}

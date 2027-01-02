//! macOS hardware & process telemetry collector (Apple Silicon & Intel, MacBook & Mac Desktop).
//! Zero `sudo` required:
//! - Battery / AC / Apple Silicon `SystemPowerIn`: `ioreg -rw0 -c AppleSmartBattery`.
//! - CPU / RAM / Model: `sysctl` + `vm_stat`.
//! - Per-app CPU & RAM: single fast `ps -Aceo pid=,pcpu=,rss=,comm=` call.
//! - Active foreground app: `lsappinfo` (works without Accessibility permission).
//! - Display info: cached `system_profiler SPDisplaysDataType`.
//! - Controls: `pmset displaysleepnow`, `pmset sleepnow`, `renice`, `kill`.

#![allow(dead_code)]

use chrono::Local;
use std::collections::HashMap;
use std::path::Path;
use std::process::Command;
use std::time::Instant;

use crate::app_catalog::canonicalize_app_identity;
use crate::types::{
    AppLiveMetric, BatteryTelemetry, CpuTempSource, GpuTempSource, GpuUtilSource,
    HardwareComponent, RawSensorTick,
};

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

pub fn apply_self_eco_qos() {}
pub fn trim_working_set() {}
pub fn cleanup_own_webview2_children() -> usize {
    0
}
pub fn harvest_muicache_icons() -> HashMap<String, String> {
    HashMap::new()
}

pub fn ctl_get_active_power_plan() -> String {
    if let Ok(out) = Command::new("pmset").arg("-g").output() {
        let s = String::from_utf8_lossy(&out.stdout).to_lowercase();
        if s.contains("lowpowermode") && s.contains("lowpowermode         1") {
            return "saver".into();
        }
        for line in s.lines() {
            if line.trim_start().starts_with("lowpowermode")
                && line.split_whitespace().last() == Some("1")
            {
                return "saver".into();
            }
        }
    }
    "balanced".into()
}

pub fn ctl_set_power_plan(_plan: &str) -> bool {
    // Switching macOS Low Power Mode programmatically requires root (`sudo pmset`),
    // so WattPulse respects macOS security boundaries without prompting for password.
    false
}

pub fn ctl_set_refresh_rate(_target_hz: u32) -> Option<u32> {
    None
}

fn find_pids_for_app_key(app_key: &str) -> Vec<u32> {
    let self_pid = std::process::id();
    let target = app_key.to_lowercase();
    let mut matched = Vec::new();
    let Ok(out) = Command::new("ps").args(["-Aceo", "pid=,comm="]).output() else {
        return matched;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        let trimmed = line.trim();
        let Some((pid_s, comm)) = trimmed.split_once(char::is_whitespace) else {
            continue;
        };
        let Ok(pid) = pid_s.trim().parse::<u32>() else {
            continue;
        };
        if pid <= 2 || pid == self_pid {
            continue;
        }
        let base = Path::new(comm.trim())
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(comm.trim());
        if let Some(id) = canonicalize_app_identity(base, Some(base), Some(base)) {
            if id.app_key.eq_ignore_ascii_case(&target) {
                matched.push(pid);
            }
        }
    }
    matched
}

pub fn ctl_set_app_eco(app_key: &str, enable: bool) -> usize {
    let pids = find_pids_for_app_key(app_key);
    let prio = if enable { "10" } else { "0" };
    let mut ok_count = 0usize;
    for pid in pids {
        if Command::new("renice")
            .args([prio, "-p", &pid.to_string()])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
        {
            ok_count += 1;
        }
    }
    ok_count
}

pub fn ctl_set_app_freeze(app_key: &str, freeze: bool) -> usize {
    let pids = find_pids_for_app_key(app_key);
    let sig = if freeze { "-STOP" } else { "-CONT" };
    let mut ok_count = 0usize;
    for pid in pids {
        if Command::new("kill")
            .args([sig, &pid.to_string()])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
        {
            ok_count += 1;
        }
    }
    ok_count
}

pub fn ctl_monitor_off() -> bool {
    Command::new("pmset")
        .arg("displaysleepnow")
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn ctl_sleep() -> bool {
    Command::new("pmset")
        .arg("sleepnow")
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn ctl_shutdown_nonforced() -> bool {
    Command::new("osascript")
        .args(["-e", "tell app \"System Events\" to shut down"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

// ============================================================================
// macOS Hardware Readers (ioreg, sysctl, vm_stat, ps, lsappinfo)
// ============================================================================

fn sysctl_string(key: &str) -> Option<String> {
    let out = Command::new("sysctl").args(["-n", key]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

fn parse_ioreg_u64(text: &str, key: &str) -> Option<u64> {
    let needle = format!("\"{key}\"");
    for line in text.lines() {
        if let Some(pos) = line.find(&needle) {
            let after = &line[pos + needle.len()..];
            if let Some((_, rhs)) = after.split_once('=') {
                let token = rhs
                    .trim()
                    .trim_end_matches(',')
                    .trim_end_matches('}')
                    .trim();
                if let Ok(v) = token.parse::<u64>() {
                    return Some(v);
                }
                if let Ok(v) = token.parse::<i64>() {
                    return Some(v as u64);
                }
            }
        }
    }
    None
}

fn parse_ioreg_bool(text: &str, key: &str) -> Option<bool> {
    let needle = format!("\"{key}\"");
    for line in text.lines() {
        if let Some(pos) = line.find(&needle) {
            let after = &line[pos + needle.len()..];
            if let Some((_, rhs)) = after.split_once('=') {
                let v = rhs.trim().to_lowercase();
                if v.starts_with("yes") || v.starts_with("true") {
                    return Some(true);
                }
                if v.starts_with("no") || v.starts_with("false") {
                    return Some(false);
                }
            }
        }
    }
    None
}

fn read_macos_battery_telemetry() -> Option<BatteryTelemetry> {
    let out = Command::new("ioreg")
        .args(["-rw0", "-c", "AppleSmartBattery"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    if !text.contains("AppleSmartBattery") {
        return None;
    }

    let ac_online = parse_ioreg_bool(&text, "ExternalConnected").unwrap_or(false);
    let charging = parse_ioreg_bool(&text, "IsCharging").unwrap_or(false);
    let cur_cap = parse_ioreg_u64(&text, "CurrentCapacity");
    let max_cap = parse_ioreg_u64(&text, "MaxCapacity").filter(|&m| m > 0);
    let percent = match (cur_cap, max_cap) {
        (Some(c), Some(m)) => Some((((c as f64 / m as f64) * 100.0).round() as i32).clamp(0, 100)),
        _ => None,
    };

    let voltage_mv = parse_ioreg_u64(&text, "Voltage").unwrap_or(0) as f64;
    let instant_ma_raw = parse_ioreg_u64(&text, "InstantAmperage")
        .or_else(|| parse_ioreg_u64(&text, "Amperage"))
        .unwrap_or(0);
    // macOS emits negative signed 64-bit integers as two's complement u64 in ioreg
    let instant_ma = instant_ma_raw as i64;
    let batt_watts = (voltage_mv * (instant_ma.unsigned_abs() as f64)) / 1_000_000.0;

    let discharge_watts = if !ac_online && instant_ma < 0 && batt_watts > 0.3 && batt_watts < 250.0 {
        Some(round1(batt_watts))
    } else {
        None
    };
    let charge_watts = if charging && instant_ma > 0 && batt_watts > 0.3 && batt_watts < 250.0 {
        Some(round1(batt_watts))
    } else {
        None
    };

    // Apple Silicon reports live whole-system power draw in mW inside PowerTelemetryData -> SystemPowerIn
    let system_input_watts = parse_ioreg_u64(&text, "SystemPowerIn")
        .map(|mw| mw as f64 / 1000.0)
        .filter(|&w| w > 0.5 && w < 300.0)
        .map(round1);

    Some(BatteryTelemetry {
        present: true,
        ac_online,
        charging,
        percent,
        discharge_watts,
        charge_watts,
        system_input_watts,
        remaining_wh: None,
    })
}

fn read_macos_mem_gb(total_gb: f64) -> (f64, f64) {
    let Ok(out) = Command::new("vm_stat").output() else {
        return (total_gb * 0.45, total_gb);
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut page_size = 16384.0_f64; // Apple Silicon default 16KB; Intel 4KB
    if let Some(first) = text.lines().next() {
        if let Some(pos) = first.find("page size of ") {
            let num = first[pos + 13..]
                .split_whitespace()
                .next()
                .and_then(|s| s.parse::<f64>().ok());
            if let Some(ps) = num {
                page_size = ps;
            }
        }
    }
    let mut active_pages = 0u64;
    let mut wired_pages = 0u64;
    let mut comp_pages = 0u64;
    for line in text.lines() {
        let parse_val = |prefix: &str| -> Option<u64> {
            line.strip_prefix(prefix)
                .map(|r| r.trim().trim_end_matches('.'))
                .and_then(|v| v.parse::<u64>().ok())
        };
        if let Some(v) = parse_val("Pages active:") {
            active_pages = v;
        } else if let Some(v) = parse_val("Pages wired down:") {
            wired_pages = v;
        } else if let Some(v) = parse_val("Pages occupied by compressor:") {
            comp_pages = v;
        }
    }
    let used_bytes = (active_pages + wired_pages + comp_pages) as f64 * page_size;
    let used_gb = (used_bytes / (1024.0 * 1024.0 * 1024.0)).clamp(0.5, total_gb);
    (used_gb, total_gb)
}

fn read_macos_frontmost_app() -> String {
    let Ok(front) = Command::new("lsappinfo").arg("front").output() else {
        return String::new();
    };
    let asn = String::from_utf8_lossy(&front.stdout).trim().to_string();
    if asn.is_empty() {
        return String::new();
    }
    let Ok(info) = Command::new("lsappinfo")
        .args(["info", "-only", "name", &asn])
        .output()
    else {
        return String::new();
    };
    let raw = String::from_utf8_lossy(&info.stdout);
    if let Some((_, rhs)) = raw.split_once('=') {
        return rhs.trim().trim_matches('"').to_string();
    }
    String::new()
}

fn detect_macos_displays(is_laptop: bool) -> Vec<HardwareComponent> {
    let mut out = Vec::new();
    if let Ok(out_cmd) = Command::new("system_profiler")
        .arg("SPDisplaysDataType")
        .output()
    {
        let text = String::from_utf8_lossy(&out_cmd.stdout);
        let mut idx = 0usize;
        let mut cur_name = String::new();
        let mut cur_builtin = false;
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.ends_with(':')
                && !trimmed.starts_with("Graphics")
                && !trimmed.starts_with("Displays")
                && line.starts_with("        ")
                && !line.starts_with("          ")
            {
                cur_name = trimmed.trim_end_matches(':').to_string();
                cur_builtin = cur_name.to_lowercase().contains("built-in")
                    || cur_name.to_lowercase().contains("color lcd")
                    || cur_name.to_lowercase().contains("liquid retina");
            } else if let Some(res) = trimmed.strip_prefix("Resolution:") {
                let res_clean = res.trim();
                let is_internal = is_laptop && (cur_builtin || idx == 0);
                let (w, max_w) = if is_internal { (4.5, 9.5) } else { (28.0, 48.0) };
                out.push(HardwareComponent {
                    id: format!("display-{idx}"),
                    name: if cur_name.is_empty() {
                        format!("Màn hình #{}", idx + 1)
                    } else {
                        cur_name.clone()
                    },
                    category: "display".into(),
                    sub_type: "monitor".into(),
                    connection_type: if is_internal {
                        "Internal Built-in (MacBook)".into()
                    } else {
                        "Thunderbolt / HDMI".into()
                    },
                    watts: w,
                    base_watts: Some(w),
                    max_watts: max_w,
                    source: "estimated".into(),
                    status: "active".into(),
                    details: res_clean.to_string(),
                    ..Default::default()
                });
                idx += 1;
            }
        }
    }
    if out.is_empty() {
        out.push(HardwareComponent {
            id: "display-0".into(),
            name: if is_laptop { "Màn hình MacBook".into() } else { "Màn hình chính".into() },
            category: "display".into(),
            sub_type: "monitor".into(),
            connection_type: if is_laptop {
                "Internal Built-in (MacBook)".into()
            } else {
                "Thunderbolt / HDMI".into()
            },
            watts: if is_laptop { 4.5 } else { 28.0 },
            base_watts: Some(if is_laptop { 4.5 } else { 28.0 }),
            max_watts: if is_laptop { 9.5 } else { 48.0 },
            source: "estimated".into(),
            status: "active".into(),
            details: "macOS Display".into(),
            ..Default::default()
        });
    }
    out
}

pub struct TelemetryCollector {
    cpu_name: String,
    cpu_logical: usize,
    ram_total_gb: f64,
    is_apple_silicon: bool,
    cached_displays: Vec<HardwareComponent>,
    last_hw_refresh: Instant,
}

impl TelemetryCollector {
    pub fn new() -> Self {
        let cpu_name = sysctl_string("machdep.cpu.brand_string")
            .unwrap_or_else(|| "Apple Silicon".into());
        let is_apple_silicon = cpu_name.to_lowercase().contains("apple") || cfg!(target_arch = "aarch64");
        let cpu_logical = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(8);
        let ram_total_gb = sysctl_string("hw.memsize")
            .and_then(|s| s.parse::<u64>().ok())
            .map(|b| b as f64 / (1024.0 * 1024.0 * 1024.0))
            .unwrap_or(16.0);
        let is_laptop = read_macos_battery_telemetry().is_some();

        Self {
            cpu_name,
            cpu_logical,
            ram_total_gb,
            is_apple_silicon,
            cached_displays: detect_macos_displays(is_laptop),
            last_hw_refresh: Instant::now(),
        }
    }

    pub fn collect_tick(&mut self) -> RawSensorTick {
        let now_ms = Local::now().timestamp_millis();
        let battery = read_macos_battery_telemetry();
        let is_laptop = battery.as_ref().map(|b| b.present).unwrap_or(false);

        if self.last_hw_refresh.elapsed().as_secs() >= 20 {
            self.cached_displays = detect_macos_displays(is_laptop);
            self.last_hw_refresh = Instant::now();
        }

        let (ram_used_gb, ram_total_gb) = read_macos_mem_gb(self.ram_total_gb);
        let front_name = read_macos_frontmost_app();
        let (apps, fg_app_key, total_cpu_pct) = self.sample_processes(&front_name);

        let tdp = if self.is_apple_silicon {
            if self.cpu_name.to_lowercase().contains("max") {
                65.0
            } else if self.cpu_name.to_lowercase().contains("pro") {
                40.0
            } else {
                22.0
            }
        } else if is_laptop {
            45.0
        } else {
            75.0
        };

        // Anchor CPU/GPU split to real AppleSmartBattery / SystemPowerIn when available!
        let measured_sys_w = battery
            .as_ref()
            .and_then(|b| b.system_input_watts.or(b.discharge_watts));
        let (cpu_w, cpu_real, gpu_w) = if let Some(sys_w) = measured_sys_w {
            let non_compute = 5.5;
            let compute = (sys_w - non_compute).max(1.5);
            (compute * 0.72, true, compute * 0.28)
        } else {
            let idle = tdp * 0.14;
            let c_w = idle + (tdp - idle) * (total_cpu_pct / 100.0).powf(0.85);
            (c_w, false, if self.is_apple_silicon { 1.8 } else { 4.5 })
        };

        let ram_w = if self.is_apple_silicon { 1.2 } else { 2.8 };
        let mb_w = if is_laptop { 3.0 } else { 8.5 };
        let storage_w = 1.0;
        let cooling_w = if self.is_apple_silicon { 0.4 } else { 1.8 };

        let mut components = vec![
            HardwareComponent {
                id: "cpu-0".into(),
                name: self.cpu_name.clone(),
                category: "compute".into(),
                sub_type: "cpu".into(),
                connection_type: "SoC / Socket".into(),
                watts: round1(cpu_w),
                base_watts: Some(round1(cpu_w)),
                max_watts: tdp,
                source: if cpu_real { "sensor".into() } else { "estimated".into() },
                status: if total_cpu_pct >= 10.0 { "active".into() } else { "idle".into() },
                details: format!(
                    "{} · {:.0}% ({} luồng)",
                    if cpu_real { "AppleSmartBattery / Telemetry" } else { "Ước tính SoC" },
                    total_cpu_pct,
                    self.cpu_logical
                ),
                ..Default::default()
            },
            HardwareComponent {
                id: "gpu-0".into(),
                name: if self.is_apple_silicon {
                    format!("{} GPU", self.cpu_name)
                } else {
                    "macOS GPU".into()
                },
                category: "compute".into(),
                sub_type: "gpu".into(),
                connection_type: if self.is_apple_silicon { "Unified SoC".into() } else { "PCIe".into() },
                watts: round1(gpu_w),
                base_watts: Some(round1(gpu_w)),
                max_watts: tdp * 0.8,
                source: if cpu_real { "sensor".into() } else { "estimated".into() },
                status: "active".into(),
                details: "Đồ họa hệ thống".into(),
                ..Default::default()
            },
            HardwareComponent {
                id: "ram-0".into(),
                name: format!("Bộ nhớ ({:.0} GB)", ram_total_gb),
                category: "system".into(),
                sub_type: "ram".into(),
                connection_type: if self.is_apple_silicon { "Unified Memory".into() } else { "DIMM".into() },
                watts: round1(ram_w),
                base_watts: Some(round1(ram_w)),
                max_watts: 8.0,
                source: "estimated".into(),
                status: "active".into(),
                details: format!("Đang dùng {:.1} / {:.0} GB", ram_used_gb, ram_total_gb),
                ..Default::default()
            },
            HardwareComponent {
                id: "mb-0".into(),
                name: if is_laptop { "Bo mạch MacBook".into() } else { "Bo mạch Mac".into() },
                category: "system".into(),
                sub_type: "motherboard".into(),
                connection_type: "Internal".into(),
                watts: round1(mb_w),
                base_watts: Some(round1(mb_w)),
                max_watts: 15.0,
                source: "estimated".into(),
                status: "active".into(),
                details: "Mạch nguồn, Wi-Fi, Bluetooth & điều khiển".into(),
                ..Default::default()
            },
            HardwareComponent {
                id: "storage-0".into(),
                name: "Ổ cứng SSD NVMe".into(),
                category: "system".into(),
                sub_type: "storage".into(),
                connection_type: "Internal SSD".into(),
                watts: round1(storage_w),
                base_watts: Some(round1(storage_w)),
                max_watts: 5.0,
                source: "estimated".into(),
                status: "active".into(),
                details: "SSD tích hợp".into(),
                ..Default::default()
            },
            HardwareComponent {
                id: "cooling-0".into(),
                name: "Hệ thống tản nhiệt".into(),
                category: "system".into(),
                sub_type: "cooling".into(),
                connection_type: "Internal".into(),
                watts: round1(cooling_w),
                base_watts: Some(round1(cooling_w)),
                max_watts: 6.0,
                source: "estimated".into(),
                status: "active".into(),
                details: "Tản nhiệt hệ thống".into(),
                ..Default::default()
            },
        ];

        let mut display_w_total = 0.0;
        for d in &self.cached_displays {
            display_w_total += d.watts;
            components.push(d.clone());
        }

        // Attribute watts to sampled apps (using idle-equiv floor so idle apps don't absorb 100% CPU/GPU)
        let mut final_apps = apps;
        const CPU_IDLE_EQUIV_PCT: f64 = 10.0;
        let sum_cpu: f64 = final_apps.iter().map(|a| a.cpu_pct).sum::<f64>();
        let cpu_denom = (sum_cpu + CPU_IDLE_EQUIV_PCT).max(1.0);
        let ram_total_mb = ram_total_gb * 1024.0;
        let active_gpu_weights: Vec<f64> = final_apps
            .iter()
            .map(|a| {
                let cpu_share = (a.cpu_pct / cpu_denom).clamp(0.0, 1.0);
                if gpu_w > 1.0 && (a.cpu_pct >= 0.5 || a.is_foreground) {
                    if a.is_foreground {
                        0.55 + 0.45 * cpu_share
                    } else {
                        0.45 * cpu_share
                    }
                } else {
                    0.0
                }
            })
            .collect();
        let gpu_weight_sum: f64 = active_gpu_weights.iter().sum::<f64>().max(1.0);
        for (app, gpu_weight) in final_apps.iter_mut().zip(active_gpu_weights.into_iter()) {
            let share = (app.cpu_pct / cpu_denom).clamp(0.0, 1.0);
            let app_ram_w = ram_w * (app.ram_mb / ram_total_mb.max(1024.0)).clamp(0.0, 1.0);
            let app_cpu_w = cpu_w * share + app_ram_w;
            let app_gpu_w = if sum_cpu >= 0.5 && gpu_weight > 0.0 {
                gpu_w * (gpu_weight / gpu_weight_sum).clamp(0.0, 1.0)
            } else {
                0.0
            };
            app.cpu_watts = round1(app_cpu_w);
            app.gpu_watts = round1(app_gpu_w);
            app.watts = round1(app.cpu_watts + app.gpu_watts);
        }
        final_apps.sort_by(|a, b| b.watts.partial_cmp(&a.watts).unwrap_or(std::cmp::Ordering::Equal));
        final_apps.truncate(24);

        let dc_internal = cpu_w + gpu_w + ram_w + mb_w + storage_w + cooling_w;
        RawSensorTick {
            thermal_ids: Default::default(),
            ts: now_ms,
            cpu_watts: round1(cpu_w),
            cpu_sensor_real: cpu_real,
            cpu_util_pct: round1(total_cpu_pct),
            cpu_temp_c: 0.0,
            cpu_temp_source: Some(CpuTempSource::None),
            cpu_temp_age_ms: None,
            gpu_watts: round1(gpu_w),
            gpu_sensor_real: cpu_real,
            gpu_util_pct: 0.0,
            gpu_util_source: Some(GpuUtilSource::Unavailable),
            gpu_video_encode_pct: 0.0,
            gpu_video_decode_pct: 0.0,
            gpu_temp_c: 0.0,
            gpu_temp_source: Some(GpuTempSource::None),
            ram_watts: round1(ram_w),
            ram_used_gb: round1(ram_used_gb),
            ram_total_gb: round1(ram_total_gb),
            disk_pct: 0.0,
            dc_internal_watts: round1(dc_internal),
            display_watts: round1(display_w_total),
            idle_sec: 0.0,
            user_active: true,
            foreground_app_key: fg_app_key,
            foreground_process_activity: None,
            foreground_title: front_name,
            is_fullscreen_app: false,
            active_power_plan: ctl_get_active_power_plan(),
            current_refresh_hz: 60,
            supported_refresh_rates: vec![60],
            battery,
            display_off_confirmed: false,
            presentation_mode_active: false,
            media_activity: Vec::new(),
            compute_processes: Vec::new(),
            sleep_to_shutdown_capability: Some(
                crate::media_activity::probe_sleep_to_shutdown_capability(),
            ),
            components,
            apps: final_apps,
        }
    }

    fn sample_processes(&self, front_name: &str) -> (Vec<AppLiveMetric>, String, f64) {
        let Ok(out) = Command::new("ps")
            .args(["-Aceo", "pid=,pcpu=,rss=,comm="])
            .output()
        else {
            return (Vec::new(), String::new(), 0.0);
        };
        let text = String::from_utf8_lossy(&out.stdout);
        let front_low = front_name.to_lowercase();
        let mut agg: HashMap<String, AppLiveMetric> = HashMap::new();
        let mut sum_pcpu_all = 0.0_f64;
        let mut fg_key = String::new();

        for line in text.lines() {
            let mut parts = line.split_whitespace();
            let Some(_pid) = parts.next() else { continue };
            let Some(pcpu_s) = parts.next() else { continue };
            let Some(rss_s) = parts.next() else { continue };
            let comm_rest: Vec<&str> = parts.collect();
            if comm_rest.is_empty() {
                continue;
            }
            let comm_full = comm_rest.join(" ");
            let pcpu = pcpu_s.parse::<f64>().unwrap_or(0.0);
            let rss_kb = rss_s.parse::<f64>().unwrap_or(0.0);
            sum_pcpu_all += pcpu;

            let cpu_pct = (pcpu / (self.cpu_logical as f64)).clamp(0.0, 100.0);
            let ram_mb = rss_kb / 1024.0;
            let base = Path::new(&comm_full)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&comm_full);

            let Some(id) = canonicalize_app_identity(base, Some(base), Some(base)) else {
                continue;
            };
            let is_fg = !front_low.is_empty()
                && (id.name.to_lowercase() == front_low || base.to_lowercase() == front_low);
            if is_fg {
                fg_key = id.app_key.clone();
            }
            if !is_fg && cpu_pct < 0.1 && ram_mb < 90.0 {
                continue;
            }
            agg.entry(id.app_key.clone())
                .and_modify(|e| {
                    e.cpu_pct = round1(e.cpu_pct + cpu_pct);
                    e.ram_mb = (e.ram_mb + ram_mb).round();
                    if is_fg {
                        e.is_foreground = true;
                    }
                })
                .or_insert(AppLiveMetric {
                    app_key: id.app_key,
                    name: id.name,
                    exe_name: id.exe_name,
                    exe_path: comm_full,
                    watts: 0.0,
                    cpu_watts: 0.0,
                    gpu_watts: 0.0,
                    cpu_pct: round1(cpu_pct),
                    gpu_pct: 0.0,
                    ram_mb: ram_mb.round(),
                    is_foreground: is_fg,
                    window_title: if is_fg { front_name.to_string() } else { String::new() },
                    category: Some(id.category),
                    icon_base64: None,
                });
        }

        let total_cpu_pct = (sum_pcpu_all / (self.cpu_logical as f64)).clamp(0.0, 100.0);
        (agg.into_values().collect(), fg_key, total_cpu_pct)
    }
}

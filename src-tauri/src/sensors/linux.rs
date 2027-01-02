//! Linux hardware & process telemetry collector (Desktop & Laptop).
//! - CPU power: `/sys/class/powercap/intel-rapl*` (Intel/AMD RAPL energy_uj) + hwmon fallback.
//! - Laptop Battery & AC: `/sys/class/power_supply/BAT*/power_now` (or `current_now * voltage_now`).
//! - GPU power: dynamic `libnvidia-ml.so.1` (NVML) + AMD/Intel DRM `hwmon` (`power1_average`).
//! - Per-app attribution: `/proc/<pid>/stat` + `/proc/<pid>/comm` + `/proc/<pid>/statm`.
//! - System controls: `powerprofilesctl`, `xset dpms`, `systemctl suspend`, `renice`, `kill`.

#![allow(dead_code)]

use chrono::Local;
use libloading::Library;
use std::collections::{HashMap, HashSet};
use std::ffi::{c_char, c_uint, c_void, CStr};
use std::fs;
use std::path::{Path, PathBuf};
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
    if let Ok(out) = Command::new("powerprofilesctl").arg("get").output() {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_lowercase();
            if s.contains("performance") {
                return "high".into();
            }
            if s.contains("power-saver") {
                return "saver".into();
            }
            return "balanced".into();
        }
    }
    "balanced".into()
}

pub fn ctl_set_power_plan(plan: &str) -> bool {
    let profile = match plan {
        "high" => "performance",
        "saver" => "power-saver",
        _ => "balanced",
    };
    Command::new("powerprofilesctl")
        .args(["set", profile])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn ctl_set_refresh_rate(_target_hz: u32) -> Option<u32> {
    None
}

#[cfg(feature = "github-updater")]
pub fn update_process_busy(matches: fn(&str) -> bool) -> bool {
    let Ok(entries) = fs::read_dir("/proc") else { return true };
    let mut saw_self = false;
    for entry in entries {
        let Ok(entry) = entry else { return true };
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else { continue };
        match fs::read(entry.path().join("comm")) {
            Ok(name) => {
                saw_self |= pid == std::process::id();
                if matches(&String::from_utf8_lossy(&name)) { return true; }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return true,
        }
    }
    !saw_self
}

fn find_pids_for_app_key(app_key: &str) -> Vec<u32> {
    let self_pid = std::process::id();
    let target = app_key.to_lowercase();
    let mut matched = Vec::new();
    let Ok(entries) = fs::read_dir("/proc") else {
        return matched;
    };
    for entry in entries.flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        if pid <= 2 || pid == self_pid {
            continue;
        }
        let comm = fs::read_to_string(format!("/proc/{pid}/comm"))
            .unwrap_or_default()
            .trim()
            .to_string();
        if comm.is_empty() {
            continue;
        }
        if let Some(id) = canonicalize_app_identity(&comm, Some(&comm), Some(&comm)) {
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
            .args(["-n", prio, "-p", &pid.to_string()])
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
    if Command::new("xset")
        .args(["dpms", "force", "off"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
    {
        return true;
    }
    Command::new("dbus-send")
        .args([
            "--session",
            "--dest=org.gnome.ScreenSaver",
            "--type=method_call",
            "/org/gnome/ScreenSaver",
            "org.gnome.ScreenSaver.SetActive",
            "boolean:true",
        ])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn ctl_sleep() -> bool {
    Command::new("systemctl")
        .arg("suspend")
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn ctl_shutdown_nonforced() -> bool {
    Command::new("systemctl")
        .arg("poweroff")
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

// ============================================================================
// Linux Hardware Sensors (RAPL, Battery, NVML, DRM hwmon, /proc)
// ============================================================================

struct RaplZone {
    energy_path: PathBuf,
    max_range_uj: u64,
    is_dram: bool,
    last_uj: Option<u64>,
    last_ts: Instant,
}

struct RaplReader {
    zones: Vec<RaplZone>,
}

impl RaplReader {
    fn new() -> Self {
        let mut zones = Vec::new();
        let base = Path::new("/sys/class/powercap");
        if let Ok(entries) = fs::read_dir(base) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if !name.starts_with("intel-rapl:") {
                    continue;
                }
                let dir = entry.path();
                let energy_path = dir.join("energy_uj");
                if fs::read_to_string(&energy_path).is_err() {
                    continue;
                }
                let zone_name = fs::read_to_string(dir.join("name"))
                    .unwrap_or_default()
                    .trim()
                    .to_lowercase();
                let is_pkg = zone_name.starts_with("package");
                let is_dram = zone_name == "dram";
                if !is_pkg && !is_dram {
                    continue;
                }
                let max_range_uj = fs::read_to_string(dir.join("max_energy_range_uj"))
                    .ok()
                    .and_then(|s| s.trim().parse::<u64>().ok())
                    .unwrap_or(262_143_288_509);
                let init_uj = fs::read_to_string(&energy_path)
                    .ok()
                    .and_then(|s| s.trim().parse::<u64>().ok());
                zones.push(RaplZone {
                    energy_path,
                    max_range_uj,
                    is_dram,
                    last_uj: init_uj,
                    last_ts: Instant::now(),
                });
            }
        }
        Self { zones }
    }

    /// Returns `(package_watts, dram_watts)` from Linux powercap RAPL counters.
    fn sample(&mut self) -> (f64, f64) {
        let mut pkg_w = 0.0_f64;
        let mut dram_w = 0.0_f64;
        for z in &mut self.zones {
            let Ok(raw) = fs::read_to_string(&z.energy_path) else {
                continue;
            };
            let Ok(cur_uj) = raw.trim().parse::<u64>() else {
                continue;
            };
            let dt = z.last_ts.elapsed().as_secs_f64();
            z.last_ts = Instant::now();
            if let Some(prev) = z.last_uj {
                if dt >= 0.15 {
                    let delta_uj = if cur_uj >= prev {
                        cur_uj - prev
                    } else {
                        (z.max_range_uj.saturating_sub(prev)).saturating_add(cur_uj)
                    };
                    let watts = (delta_uj as f64 / 1_000_000.0) / dt;
                    if watts > 0.05 && watts < 400.0 {
                        if z.is_dram {
                            dram_w += watts;
                        } else {
                            pkg_w += watts;
                        }
                    }
                }
            }
            z.last_uj = Some(cur_uj);
        }
        (pkg_w, dram_w)
    }
}

#[repr(C)]
struct NvmlUtilization {
    gpu: c_uint,
    memory: c_uint,
}

#[repr(C)]
struct NvmlMemory {
    total: u64,
    free: u64,
    used: u64,
}

type FnNvmlInit = unsafe extern "C" fn() -> c_uint;
type FnNvmlGetHandle = unsafe extern "C" fn(c_uint, *mut *mut c_void) -> c_uint;
type FnNvmlGetName = unsafe extern "C" fn(*mut c_void, *mut c_char, c_uint) -> c_uint;
type FnNvmlGetPower = unsafe extern "C" fn(*mut c_void, *mut c_uint) -> c_uint;
type FnNvmlGetUtil = unsafe extern "C" fn(*mut c_void, *mut NvmlUtilization) -> c_uint;
type FnNvmlGetTemp = unsafe extern "C" fn(*mut c_void, c_uint, *mut c_uint) -> c_uint;
type FnNvmlGetMem = unsafe extern "C" fn(*mut c_void, *mut NvmlMemory) -> c_uint;

struct LinuxNvml {
    _lib: Option<Library>,
    device: *mut c_void,
    name: String,
    fn_power: Option<FnNvmlGetPower>,
    fn_util: Option<FnNvmlGetUtil>,
    fn_temp: Option<FnNvmlGetTemp>,
    fn_mem: Option<FnNvmlGetMem>,
}

unsafe impl Send for LinuxNvml {}

impl LinuxNvml {
    fn new() -> Self {
        let empty = Self {
            _lib: None,
            device: std::ptr::null_mut(),
            name: String::new(),
            fn_power: None,
            fn_util: None,
            fn_temp: None,
            fn_mem: None,
        };
        let lib = unsafe {
            Library::new("libnvidia-ml.so.1")
                .or_else(|_| Library::new("libnvidia-ml.so"))
        };
        let Ok(lib) = lib else {
            return empty;
        };
        unsafe {
            let Ok(init) = lib.get::<FnNvmlInit>(b"nvmlInit_v2\0") else {
                return empty;
            };
            if init() != 0 {
                return empty;
            }
            let Ok(get_handle) = lib.get::<FnNvmlGetHandle>(b"nvmlDeviceGetHandleByIndex_v2\0")
            else {
                return empty;
            };
            let mut dev: *mut c_void = std::ptr::null_mut();
            if get_handle(0, &mut dev) != 0 || dev.is_null() {
                return empty;
            }
            let mut name = "NVIDIA GPU".to_string();
            if let Ok(get_name) = lib.get::<FnNvmlGetName>(b"nvmlDeviceGetName\0") {
                let mut buf = [0 as c_char; 96];
                if get_name(dev, buf.as_mut_ptr(), 96) == 0 {
                    if let Ok(s) = CStr::from_ptr(buf.as_ptr()).to_str() {
                        if !s.trim().is_empty() {
                            name = s.trim().to_string();
                        }
                    }
                }
            }
            let fn_power = lib.get::<FnNvmlGetPower>(b"nvmlDeviceGetPowerUsage\0").ok().map(|f| *f);
            let fn_util = lib.get::<FnNvmlGetUtil>(b"nvmlDeviceGetUtilizationRates\0").ok().map(|f| *f);
            let fn_temp = lib.get::<FnNvmlGetTemp>(b"nvmlDeviceGetTemperature\0").ok().map(|f| *f);
            let fn_mem = lib.get::<FnNvmlGetMem>(b"nvmlDeviceGetMemoryInfo\0").ok().map(|f| *f);
            Self {
                _lib: Some(lib),
                device: dev,
                name,
                fn_power,
                fn_util,
                fn_temp,
                fn_mem,
            }
        }
    }

    fn read(&self) -> Option<(f64, f64, f64, f64, f64)> {
        if self.device.is_null() {
            return None;
        }
        unsafe {
            let mut mw = 0u32;
            let p_fn = self.fn_power?;
            if p_fn(self.device, &mut mw) != 0 || mw < 50 {
                return None;
            }
            let watts = mw as f64 / 1000.0;
            if !watts.is_finite() || !(0.05..=1200.0).contains(&watts) {
                return None;
            }
            let mut util_pct = 0.0;
            if let Some(u_fn) = self.fn_util {
                let mut u = NvmlUtilization { gpu: 0, memory: 0 };
                if u_fn(self.device, &mut u) == 0 {
                    util_pct = u.gpu as f64;
                }
            }
            let mut temp_c = 0.0;
            if let Some(t_fn) = self.fn_temp {
                let mut t = 0u32;
                if t_fn(self.device, 0, &mut t) == 0 {
                    temp_c = t as f64;
                }
            }
            let (mut v_used_gb, mut v_tot_gb) = (0.0, 0.0);
            if let Some(m_fn) = self.fn_mem {
                let mut m = NvmlMemory {
                    total: 0,
                    free: 0,
                    used: 0,
                };
                if m_fn(self.device, &mut m) == 0 {
                    v_used_gb = m.used as f64 / (1024.0 * 1024.0 * 1024.0);
                    v_tot_gb = m.total as f64 / (1024.0 * 1024.0 * 1024.0);
                }
            }
            Some((watts, util_pct, temp_c, v_used_gb, v_tot_gb))
        }
    }
}

fn read_linux_drm_gpu() -> Option<(String, f64, Option<f64>, f64, bool, String)> {
    let drm = Path::new("/sys/class/drm");
    let entries = fs::read_dir(drm).ok()?;
    for entry in entries.flatten() {
        let fname = entry.file_name().to_string_lossy().to_string();
        if !fname.starts_with("card") || fname.contains('-') {
            continue;
        }
        let dev = entry.path().join("device");
        let hwmon_dir = dev.join("hwmon");
        let mut power_w = None;
        let mut temp_c = 0.0;
        let mut sensor_id = String::new();
        let mut label = "GPU".to_string();

        if let Ok(hw_entries) = fs::read_dir(&hwmon_dir) {
            for hw in hw_entries.flatten() {
                let hp = hw.path();
                if let Ok(n) = fs::read_to_string(hp.join("name")) {
                    let nt = n.trim();
                    if !nt.is_empty() {
                        label = match nt {
                            "amdgpu" => "AMD Radeon GPU".into(),
                            "i915" | "xe" => "Intel GPU".into(),
                            other => format!("GPU ({other})"),
                        };
                    }
                }
                for pfile in ["power1_average", "power1_input"] {
                    if let Ok(raw) = fs::read_to_string(hp.join(pfile)) {
                        if let Ok(uw) = raw.trim().parse::<u64>() {
                            let w = uw as f64 / 1_000_000.0;
                            if w > 0.2 && w < 600.0 {
                                power_w = Some(w);
                                break;
                            }
                        }
                    }
                }
                if let Ok(raw) = fs::read_to_string(hp.join("temp1_input")) {
                    if let Ok(mc) = raw.trim().parse::<i64>() {
                        let c = mc as f64 / 1000.0;
                        if c > 5.0 && c < 130.0 {
                            temp_c = c;
                            sensor_id = hp.to_string_lossy().into_owned();
                        }
                    }
                }
            }
        }
        let util_opt = fs::read_to_string(dev.join("gpu_busy_percent"))
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|v| v.clamp(0.0, 100.0));

        if let Some(w) = power_w {
            return Some((label, w, util_opt, temp_c, true, sensor_id));
        }
        if let Some(util_pct) = util_opt {
            if util_pct > 0.0 {
                let est_w = 4.0 + (util_pct / 100.0) * 45.0;
                return Some((label, est_w, Some(util_pct), temp_c, false, sensor_id));
            }
        }
    }
    None
}

fn read_linux_cpu_name() -> String {
    if let Ok(content) = fs::read_to_string("/proc/cpuinfo") {
        for line in content.lines() {
            if let Some(rest) = line.strip_prefix("model name") {
                if let Some((_, val)) = rest.split_once(':') {
                    let s = val.trim();
                    if !s.is_empty() {
                        return s.to_string();
                    }
                }
            }
        }
    }
    "Linux CPU".into()
}

fn estimate_linux_cpu_tdp(cpu_name: &str, cores: usize, is_laptop: bool) -> f64 {
    let low = cpu_name.to_lowercase();
    if is_laptop {
        if low.contains("hx") || low.contains("h ") {
            55.0
        } else {
            28.0
        }
    } else if low.contains("i9-") || low.contains("ryzen 9") || cores >= 24 {
        125.0
    } else if low.contains("i7-") || low.contains("ryzen 7") || cores >= 16 {
        95.0
    } else {
        65.0
    }
}

fn read_linux_cpu_temp() -> (f64, CpuTempSource, String) {
    if let Ok(entries) = fs::read_dir("/sys/class/hwmon") {
        for entry in entries.flatten() {
            let p = entry.path();
            let name = fs::read_to_string(p.join("name"))
                .unwrap_or_default()
                .trim()
                .to_lowercase();
            if name.contains("coretemp")
                || name.contains("k10temp")
                || name.contains("zenpower")
                || name.contains("cpu_thermal")
            {
                if let Ok(raw) = fs::read_to_string(p.join("temp1_input")) {
                    if let Ok(mc) = raw.trim().parse::<i64>() {
                        let c = mc as f64 / 1000.0;
                        if c > 10.0 && c < 125.0 {
                            return (c, CpuTempSource::Hwmon, p.to_string_lossy().into_owned());
                        }
                    }
                }
            }
        }
    }
    if let Ok(entries) = fs::read_dir("/sys/class/thermal") {
        for entry in entries.flatten() {
            let p = entry.path();
            let tz_type = fs::read_to_string(p.join("type"))
                .unwrap_or_default()
                .trim()
                .to_lowercase();
            if tz_type.contains("x86_pkg") || tz_type.contains("cpu") || tz_type.contains("acpitz") {
                if let Ok(raw) = fs::read_to_string(p.join("temp")) {
                    if let Ok(mc) = raw.trim().parse::<i64>() {
                        let c = mc as f64 / 1000.0;
                        if c > 10.0 && c < 125.0 {
                            let source = if tz_type.contains("acpitz") {
                                CpuTempSource::AcpiZone
                            } else {
                                CpuTempSource::Hwmon
                            };
                            return (c, source, p.to_string_lossy().into_owned());
                        }
                    }
                }
            }
        }
    }
    (0.0, CpuTempSource::None, String::new())
}

fn read_linux_cpu_times() -> Option<(u64, u64)> {
    let content = fs::read_to_string("/proc/stat").ok()?;
    let line = content.lines().next()?;
    let nums: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .filter_map(|s| s.parse::<u64>().ok())
        .collect();
    if nums.len() < 4 {
        return None;
    }
    let idle = nums[3] + nums.get(4).copied().unwrap_or(0);
    let total: u64 = nums.iter().sum();
    Some((total.saturating_sub(idle), total))
}

fn read_linux_mem_gb() -> (f64, f64) {
    let Ok(content) = fs::read_to_string("/proc/meminfo") else {
        return (4.0, 16.0);
    };
    let mut total_kb = 0u64;
    let mut avail_kb = 0u64;
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total_kb = rest.split_whitespace().next().and_then(|s| s.parse().ok()).unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            avail_kb = rest.split_whitespace().next().and_then(|s| s.parse().ok()).unwrap_or(0);
        }
    }
    if total_kb == 0 {
        return (4.0, 16.0);
    }
    let used_kb = total_kb.saturating_sub(avail_kb);
    (
        used_kb as f64 / (1024.0 * 1024.0),
        total_kb as f64 / (1024.0 * 1024.0),
    )
}

fn read_linux_battery_telemetry() -> Option<BatteryTelemetry> {
    let ps_dir = Path::new("/sys/class/power_supply");
    let entries = fs::read_dir(ps_dir).ok()?;

    let mut has_battery = false;
    let mut ac_online = false;
    let mut saw_mains = false;
    let mut charging = false;
    let mut percent: Option<i32> = None;
    let mut discharge_w = 0.0_f64;
    let mut charge_w = 0.0_f64;

    for entry in entries.flatten() {
        let p = entry.path();
        let kind = fs::read_to_string(p.join("type"))
            .unwrap_or_default()
            .trim()
            .to_string();
        if kind.eq_ignore_ascii_case("Mains") {
            saw_mains = true;
            if fs::read_to_string(p.join("online"))
                .map(|s| s.trim() == "1")
                .unwrap_or(false)
            {
                ac_online = true;
            }
        } else if kind.eq_ignore_ascii_case("Battery") {
            let scope = fs::read_to_string(p.join("scope"))
                .unwrap_or_default()
                .trim()
                .to_lowercase();
            if scope == "device" {
                continue; // Skip mouse/headset Bluetooth batteries
            }
            has_battery = true;
            let status = fs::read_to_string(p.join("status"))
                .unwrap_or_default()
                .trim()
                .to_lowercase();
            if status == "charging" {
                charging = true;
                ac_online = true;
            } else if status == "full" || status == "not charging" {
                if !saw_mains {
                    ac_online = true;
                }
            }
            if let Ok(cap_s) = fs::read_to_string(p.join("capacity")) {
                if let Ok(c) = cap_s.trim().parse::<i32>() {
                    percent = Some(c.clamp(0, 100));
                }
            }

            let watts = fs::read_to_string(p.join("power_now"))
                .ok()
                .and_then(|s| s.trim().parse::<f64>().ok())
                .map(|uw| uw.abs() / 1_000_000.0)
                .or_else(|| {
                    let cur = fs::read_to_string(p.join("current_now"))
                        .ok()
                        .and_then(|s| s.trim().parse::<f64>().ok())?;
                    let volt = fs::read_to_string(p.join("voltage_now"))
                        .ok()
                        .and_then(|s| s.trim().parse::<f64>().ok())?;
                    Some((cur.abs() * volt.abs()) / 1e12)
                })
                .unwrap_or(0.0);

            if watts > 0.2 && watts < 350.0 {
                if status == "discharging" {
                    discharge_w += watts;
                } else if status == "charging" {
                    charge_w += watts;
                }
            }
        }
    }

    if !has_battery {
        return None;
    }

    Some(BatteryTelemetry {
        present: true,
        ac_online,
        charging,
        percent,
        discharge_watts: if discharge_w > 0.2 {
            Some(round1(discharge_w))
        } else {
            None
        },
        charge_watts: if charge_w > 0.2 {
            Some(round1(charge_w))
        } else {
            None
        },
        system_input_watts: None,
        remaining_wh: None,
    })
}

fn read_linux_backlight_pct() -> Option<u32> {
    let entries = fs::read_dir("/sys/class/backlight").ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        let cur = fs::read_to_string(p.join("brightness"))
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok())?;
        let max = fs::read_to_string(p.join("max_brightness"))
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok())?;
        if max > 0.0 {
            return Some(((cur / max) * 100.0).round().clamp(0.0, 100.0) as u32);
        }
    }
    None
}

fn detect_linux_displays(is_laptop: bool) -> Vec<HardwareComponent> {
    let mut out = Vec::new();
    let backlight = read_linux_backlight_pct();
    let mut idx = 0usize;
    if let Ok(entries) = fs::read_dir("/sys/class/drm") {
        for entry in entries.flatten() {
            let fname = entry.file_name().to_string_lossy().to_string();
            if !fname.starts_with("card") || !fname.contains('-') {
                continue;
            }
            let p = entry.path();
            let status = fs::read_to_string(p.join("status"))
                .unwrap_or_default()
                .trim()
                .to_lowercase();
            if status != "connected" {
                continue;
            }
            let mode = fs::read_to_string(p.join("modes"))
                .ok()
                .and_then(|s| s.lines().next().map(|l| l.trim().to_string()))
                .unwrap_or_else(|| "1920x1080".into());
            let low = fname.to_lowercase();
            let is_builtin = is_laptop && (low.contains("edp") || low.contains("lvds") || low.contains("dsi"));
            let (watts, max_w) = if is_builtin {
                let b = backlight.unwrap_or(70) as f64;
                let w = round1(2.2 + 4.8 * (b / 100.0));
                (w, 8.5)
            } else {
                (26.0, 40.0)
            };
            out.push(HardwareComponent {
                id: format!("display-{idx}"),
                name: if is_builtin {
                    format!("Màn hình Laptop ({mode})")
                } else {
                    format!("Màn hình #{} ({mode})", idx + 1)
                },
                category: "display".into(),
                sub_type: "monitor".into(),
                connection_type: if is_builtin {
                    "Internal eDP (Laptop)".into()
                } else {
                    "DisplayPort / HDMI".into()
                },
                watts,
                base_watts: Some(watts),
                max_watts: max_w,
                source: "estimated".into(),
                status: "active".into(),
                details: if is_builtin {
                    format!(
                        "{mode} · Độ sáng {}%",
                        backlight.map(|b| b.to_string()).unwrap_or_else(|| "~70".into())
                    )
                } else {
                    format!("{mode} · {fname}")
                },
                ..Default::default()
            });
            idx += 1;
        }
    }
    if out.is_empty() {
        let (watts, conn) = if is_laptop {
            (4.8, "Internal eDP (Laptop)")
        } else {
            (24.0, "DisplayPort / HDMI")
        };
        out.push(HardwareComponent {
            id: "display-0".into(),
            name: if is_laptop { "Màn hình Laptop".into() } else { "Màn hình chính".into() },
            category: "display".into(),
            sub_type: "monitor".into(),
            connection_type: conn.into(),
            watts,
            base_watts: Some(watts),
            max_watts: if is_laptop { 9.0 } else { 40.0 },
            source: "estimated".into(),
            status: "active".into(),
            details: "Màn hình mặc định".into(),
            ..Default::default()
        });
    }
    out
}

fn read_x11_foreground_pid() -> Option<u32> {
    let out = Command::new("xdotool")
        .args(["getwindowfocus", "getwindowpid"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout).trim().parse::<u32>().ok()
}

pub struct TelemetryCollector {
    rapl: RaplReader,
    nvml: LinuxNvml,
    cpu_name: String,
    cpu_logical: usize,
    prev_cpu_totals: Option<(u64, u64)>,
    prev_proc_ticks: HashMap<u32, u64>,
    prev_proc_time: Instant,
    cached_displays: Vec<HardwareComponent>,
    last_hw_refresh: Instant,
}

impl TelemetryCollector {
    pub fn new() -> Self {
        let cpu_name = read_linux_cpu_name();
        let cpu_logical = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        let is_laptop = read_linux_battery_telemetry().is_some();
        Self {
            rapl: RaplReader::new(),
            nvml: LinuxNvml::new(),
            cpu_name,
            cpu_logical,
            prev_cpu_totals: read_linux_cpu_times(),
            prev_proc_ticks: HashMap::new(),
            prev_proc_time: Instant::now(),
            cached_displays: detect_linux_displays(is_laptop),
            last_hw_refresh: Instant::now(),
        }
    }

    pub fn collect_tick(&mut self) -> RawSensorTick {
        let now_ms = Local::now().timestamp_millis();
        let battery = read_linux_battery_telemetry();
        let is_laptop = battery.as_ref().map(|b| b.present).unwrap_or(false);

        if self.last_hw_refresh.elapsed().as_secs() >= 12 {
            self.cached_displays = detect_linux_displays(is_laptop);
            self.last_hw_refresh = Instant::now();
        }

        // CPU utilization delta
        let cur_cpu = read_linux_cpu_times();
        let cpu_util_pct = match (self.prev_cpu_totals, cur_cpu) {
            (Some((pb, pt)), Some((cb, ct))) if ct > pt => {
                ((cb.saturating_sub(pb) as f64 / (ct - pt) as f64) * 100.0).clamp(0.0, 100.0)
            }
            _ => 0.0,
        };
        self.prev_cpu_totals = cur_cpu;

        let cpu_tdp = estimate_linux_cpu_tdp(&self.cpu_name, self.cpu_logical, is_laptop);
        let (rapl_pkg_w, rapl_dram_w) = self.rapl.sample();
        let (cpu_w, cpu_real) = if rapl_pkg_w > 0.3 {
            (rapl_pkg_w, true)
        } else {
            let idle = cpu_tdp * 0.12;
            (idle + (cpu_tdp - idle) * (cpu_util_pct / 100.0).powf(0.85), false)
        };
        let (cpu_temp_c, cpu_source, cpu_id) = read_linux_cpu_temp();

        // GPU
        let (gpu_name, gpu_w, gpu_util, gpu_temp, gpu_real, gpu_temp_source, gpu_util_source, gpu_details, gpu_id) =
            if let Some((w, u, temp, vu, vt)) = self.nvml.read() {
                (
                    self.nvml.name.clone(),
                    w,
                    u,
                    temp,
                    true,
                    if temp > 0.0 { GpuTempSource::Nvml } else { GpuTempSource::None },
                    Some(GpuUtilSource::Nvml),
                    format!("NVML · {:.0}% · {:.0}°C · {:.1}/{:.1} GB VRAM", u, temp, vu, vt),
                    self.nvml.name.clone(),
                )
            } else if let Some((name, w, u_opt, temp, real, sensor_id)) = read_linux_drm_gpu() {
                let (util_val, util_source, util_label) = match u_opt {
                    Some(u) => (u, GpuUtilSource::Drm, format!("{:.0}% (DRM)", u)),
                    None => (0.0, GpuUtilSource::Unavailable, "tải chưa sẵn sàng".to_string()),
                };
                (
                    name,
                    w,
                    util_val,
                    temp,
                    real,
                    if temp > 0.0 { GpuTempSource::Hwmon } else { GpuTempSource::None },
                    Some(util_source),
                    format!(
                        "{} · {}{}",
                        if real { "DRM hwmon thực" } else { "DRM ước tính" },
                        util_label,
                        if temp > 0.0 { format!(" · {:.0}°C", temp) } else { String::new() }
                    ),
                    sensor_id,
                )
            } else {
                (
                    "GPU tích hợp".into(),
                    if is_laptop { 2.5 } else { 6.0 },
                    0.0,
                    0.0,
                    false,
                    GpuTempSource::None,
                    Some(GpuUtilSource::Unavailable),
                    "Ước tính mặc định".into(),
                    String::new(),
                )
            };

        let (ram_used_gb, ram_total_gb) = read_linux_mem_gb();
        let ram_w = if rapl_dram_w > 0.2 {
            rapl_dram_w
        } else if is_laptop {
            (ram_total_gb / 8.0).clamp(1.0, 8.0) * 0.9 + (ram_used_gb / ram_total_gb.max(1.0)) * 1.1
        } else {
            (ram_total_gb / 8.0).clamp(1.0, 8.0) * 1.6 + (ram_used_gb / ram_total_gb.max(1.0)) * 2.2
        };
        let mb_w = if is_laptop { 4.8 + (cpu_util_pct / 100.0) * 2.2 } else { 16.0 + (cpu_util_pct / 100.0) * 4.5 };
        let storage_w = if is_laptop { 1.4 } else { 2.5 };
        let cooling_w = if is_laptop {
            0.8 + ((cpu_w + gpu_w) / 120.0).clamp(0.0, 1.0) * 2.4
        } else {
            3.5 + ((cpu_w + gpu_w) / 280.0).clamp(0.0, 1.0) * 5.5
        };

        let mut components = vec![
            HardwareComponent {
                id: "cpu-0".into(),
                name: self.cpu_name.clone(),
                category: "compute".into(),
                sub_type: "cpu".into(),
                connection_type: "Socket".into(),
                watts: round1(cpu_w),
                base_watts: Some(round1(cpu_w)),
                max_watts: cpu_tdp * 1.35,
                source: if cpu_real { "sensor".into() } else { "estimated".into() },
                status: if cpu_util_pct >= 12.0 { "active".into() } else { "idle".into() },
                details: format!(
                    "{} · {:.0}%{} ({} luồng)",
                    if cpu_real { "RAPL thực" } else { "Ước tính TDP" },
                    cpu_util_pct,
                    if cpu_temp_c > 0.0 { format!(" · {:.0}°C", cpu_temp_c) } else { String::new() },
                    self.cpu_logical
                ),
                ..Default::default()
            },
            HardwareComponent {
                id: "gpu-0".into(),
                name: gpu_name,
                category: "compute".into(),
                sub_type: "gpu".into(),
                connection_type: "PCIe".into(),
                watts: round1(gpu_w),
                base_watts: Some(round1(gpu_w)),
                max_watts: if is_laptop { 80.0 } else { 220.0 },
                source: if gpu_real { "sensor".into() } else { "estimated".into() },
                status: if gpu_util >= 10.0 { "active".into() } else { "idle".into() },
                details: gpu_details,
                ..Default::default()
            },
            HardwareComponent {
                id: "ram-0".into(),
                name: format!("Bộ nhớ RAM ({:.0} GB)", ram_total_gb),
                category: "system".into(),
                sub_type: "ram".into(),
                connection_type: "DIMM".into(),
                watts: round1(ram_w),
                base_watts: Some(round1(ram_w)),
                max_watts: 18.0,
                source: if rapl_dram_w > 0.2 { "sensor".into() } else { "estimated".into() },
                status: "active".into(),
                details: format!("Đang dùng {:.1} / {:.0} GB", ram_used_gb, ram_total_gb),
                ..Default::default()
            },
            HardwareComponent {
                id: "mb-0".into(),
                name: if is_laptop { "Bo mạch Laptop".into() } else { "Bo mạch chủ".into() },
                category: "system".into(),
                sub_type: "motherboard".into(),
                connection_type: "Internal".into(),
                watts: round1(mb_w),
                base_watts: Some(round1(mb_w)),
                max_watts: 30.0,
                source: "estimated".into(),
                status: "active".into(),
                details: "Chipset, VRM & mạch điều khiển".into(),
                ..Default::default()
            },
            HardwareComponent {
                id: "storage-0".into(),
                name: "Ổ cứng SSD / NVMe".into(),
                category: "system".into(),
                sub_type: "storage".into(),
                connection_type: "NVMe / SATA".into(),
                watts: round1(storage_w),
                base_watts: Some(round1(storage_w)),
                max_watts: 8.0,
                source: "estimated".into(),
                status: "active".into(),
                details: "Ước tính tải lưu trữ".into(),
                ..Default::default()
            },
            HardwareComponent {
                id: "cooling-0".into(),
                name: "Hệ thống tản nhiệt".into(),
                category: "system".into(),
                sub_type: "cooling".into(),
                connection_type: "PWM".into(),
                watts: round1(cooling_w),
                base_watts: Some(round1(cooling_w)),
                max_watts: 15.0,
                source: "estimated".into(),
                status: "active".into(),
                details: "Quạt tản nhiệt hệ thống".into(),
                ..Default::default()
            },
        ];

        let mut display_w_total = 0.0;
        for d in &self.cached_displays {
            display_w_total += d.watts;
            components.push(d.clone());
        }

        let (apps, fg_app_key) = self.collect_live_apps(cpu_w, gpu_w, ram_w, ram_total_gb * 1024.0);
        let dc_internal = cpu_w + gpu_w + ram_w + mb_w + storage_w + cooling_w;

        RawSensorTick {
            thermal_ids: crate::types::ThermalIds { cpu: cpu_id, gpu: gpu_id },
            ts: now_ms,
            cpu_watts: round1(cpu_w),
            cpu_sensor_real: cpu_real,
            cpu_util_pct: round1(cpu_util_pct),
            cpu_temp_c: round1(cpu_temp_c),
            cpu_temp_source: Some(cpu_source),
            cpu_temp_age_ms: None,
            gpu_watts: round1(gpu_w),
            gpu_sensor_real: gpu_real,
            gpu_util_pct: round1(gpu_util),
            gpu_util_source,
            gpu_video_encode_pct: 0.0,
            gpu_video_decode_pct: 0.0,
            gpu_temp_c: round1(gpu_temp),
            gpu_temp_source: Some(gpu_temp_source),
            ram_watts: round1(ram_w),
            ram_used_gb: round1(ram_used_gb),
            ram_total_gb: round1(ram_total_gb),
            disk_pct: 0.0,
            dc_internal_watts: round1(dc_internal),
            display_watts: round1(display_w_total),
            idle_sec: 0.0,
            user_active: true,
            foreground_app_key: fg_app_key,
            foreground_title: String::new(),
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
            apps,
        }
    }

    fn collect_live_apps(
        &mut self,
        cpu_w: f64,
        gpu_w: f64,
        ram_w: f64,
        ram_total_mb: f64,
    ) -> (Vec<AppLiveMetric>, String) {
        let elapsed = self.prev_proc_time.elapsed().as_secs_f64().max(0.2);
        self.prev_proc_time = Instant::now();
        let fg_pid = read_x11_foreground_pid();
        let clk_tck = 100.0_f64; // Standard USER_HZ on Linux
        let denom = elapsed * clk_tck * (self.cpu_logical as f64);

        let mut next_ticks: HashMap<u32, u64> = HashMap::new();
        let mut agg: HashMap<String, AppLiveMetric> = HashMap::new();
        let mut fg_key = String::new();
        let mut seen_keys = HashSet::new();

        let Ok(entries) = fs::read_dir("/proc") else {
            return (Vec::new(), String::new());
        };
        for entry in entries.flatten() {
            let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
                continue;
            };
            if pid <= 2 {
                continue;
            }
            let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
                continue;
            };
            let Some(rparen) = stat.rfind(')') else {
                continue;
            };
            let fields: Vec<&str> = stat[rparen + 2..].split_whitespace().collect();
            if fields.len() < 15 {
                continue;
            }
            let utime = fields[11].parse::<u64>().unwrap_or(0);
            let stime = fields[12].parse::<u64>().unwrap_or(0);
            let total_ticks = utime.saturating_add(stime);
            next_ticks.insert(pid, total_ticks);

            let cpu_pct = self
                .prev_proc_ticks
                .get(&pid)
                .map(|&prev| {
                    if total_ticks >= prev {
                        (((total_ticks - prev) as f64 / denom) * 100.0).clamp(0.0, 100.0)
                    } else {
                        0.0
                    }
                })
                .unwrap_or(0.0);

            let rss_pages = fs::read_to_string(format!("/proc/{pid}/statm"))
                .ok()
                .and_then(|s| s.split_whitespace().nth(1).and_then(|v| v.parse::<u64>().ok()))
                .unwrap_or(0);
            let ram_mb = (rss_pages as f64 * 4096.0) / (1024.0 * 1024.0);
            if ram_mb < 1.0 && cpu_pct < 0.1 {
                continue; // Kernel thread
            }

            let comm = fs::read_to_string(format!("/proc/{pid}/comm"))
                .unwrap_or_default()
                .trim()
                .to_string();
            if comm.is_empty() {
                continue;
            }
            let Some(id) = canonicalize_app_identity(&comm, Some(&comm), Some(&comm)) else {
                continue;
            };
            let is_fg = fg_pid == Some(pid);
            if is_fg {
                fg_key = id.app_key.clone();
            }
            if !is_fg && cpu_pct < 0.1 && ram_mb < 85.0 {
                continue;
            }
            seen_keys.insert(id.app_key.clone());
            agg.entry(id.app_key.clone())
                .and_modify(|e| {
                    e.cpu_pct += cpu_pct;
                    e.ram_mb += ram_mb;
                    if is_fg {
                        e.is_foreground = true;
                    }
                })
                .or_insert(AppLiveMetric {
                    app_key: id.app_key,
                    name: id.name,
                    exe_name: id.exe_name,
                    exe_path: comm,
                    watts: 0.0,
                    cpu_watts: 0.0,
                    gpu_watts: 0.0,
                    cpu_pct,
                    gpu_pct: 0.0,
                    ram_mb,
                    is_foreground: is_fg,
                    window_title: String::new(),
                    category: Some(id.category),
                    icon_base64: None,
                });
        }
        self.prev_proc_ticks = next_ticks;

        let mut list: Vec<AppLiveMetric> = agg.into_values().collect();
        const CPU_IDLE_EQUIV_PCT: f64 = 10.0;
        let sum_cpu: f64 = list.iter().map(|a| a.cpu_pct).sum::<f64>();
        let cpu_denom = (sum_cpu + CPU_IDLE_EQUIV_PCT).max(1.0);
        let active_gpu_weights: Vec<f64> = list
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
        for (app, gpu_weight) in list.iter_mut().zip(active_gpu_weights.into_iter()) {
            let cpu_share = (app.cpu_pct / cpu_denom).clamp(0.0, 1.0);
            let app_ram_w = ram_w * (app.ram_mb / ram_total_mb.max(1024.0)).clamp(0.0, 1.0);
            let app_cpu_w = cpu_w * cpu_share + app_ram_w;
            let app_gpu_w = if sum_cpu >= 0.5 && gpu_weight > 0.0 {
                gpu_w * (gpu_weight / gpu_weight_sum).clamp(0.0, 1.0)
            } else {
                0.0
            };
            app.cpu_watts = round1(app_cpu_w);
            app.gpu_watts = round1(app_gpu_w);
            app.watts = round1(app.cpu_watts + app.gpu_watts);
            app.cpu_pct = round1(app.cpu_pct);
            app.ram_mb = app.ram_mb.round();
        }
        list.sort_by(|a, b| b.watts.partial_cmp(&a.watts).unwrap_or(std::cmp::Ordering::Equal));
        if fg_key.is_empty() {
            if let Some(first) = list.first() {
                fg_key = first.app_key.clone();
            }
        }
        list.truncate(24);
        (list, fg_key)
    }
}

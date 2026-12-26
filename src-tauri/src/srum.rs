use chrono::{DateTime, Local, NaiveDateTime, TimeZone, Timelike};
use std::collections::HashMap;
#[cfg(target_os = "windows")]
use std::fs;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
#[cfg(target_os = "windows")]
use std::process::Command;

use crate::app_catalog::canonicalize_app_identity;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Debug, Clone)]
pub struct WindowsBackfillDay {
    pub date: String,
    pub hour_active_sec: Vec<f64>,
}

#[derive(Debug, Clone)]
pub struct WindowsBackfillPayload {
    pub generated_at: i64,
    pub session_count: usize,
    pub days: Vec<WindowsBackfillDay>,
    pub app_icons: HashMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct SrumAppHourRecord {
    pub date: String,
    pub hour: u32,
    pub app_key: String,
    pub name: String,
    pub exe_name: String,
    pub energy_kwh: f64,
    pub cpu_energy_kwh: f64,
    pub active_sec: f64,
    pub is_foreground: bool,
    pub category: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SrumParseResult {
    pub records: Vec<SrumAppHourRecord>,
    pub row_count: usize,
    pub has_energy_mj: bool,
}

fn split_csv_line(line: &str) -> Vec<String> {
    let mut cols = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '"' {
            if in_quotes && i + 1 < chars.len() && chars[i + 1] == '"' {
                cur.push('"');
                i += 1;
            } else {
                in_quotes = !in_quotes;
            }
        } else if ch == ',' && !in_quotes {
            cols.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(ch);
        }
        i += 1;
    }
    cols.push(cur.trim().to_string());
    cols
}

fn parse_srum_timestamp(raw: &str) -> Option<DateTime<Local>> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    // Handle "2026-12-25:14:00:00" or "2026-12-25 14:00:00" or RFC3339
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.with_timezone(&Local));
    }
    let cleaned = if s.len() >= 19 && s.as_bytes().get(10) == Some(&b':') {
        format!("{} {}", &s[..10], &s[11..])
    } else {
        s.replace('T', " ")
    };
    let clean_no_frac = cleaned.split('.').next().unwrap_or(&cleaned);
    for fmt in ["%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M", "%m/%d/%Y %H:%M:%S"] {
        if let Ok(ndt) = NaiveDateTime::parse_from_str(clean_no_frac, fmt) {
            if let Some(local_dt) = Local.from_local_datetime(&ndt).single() {
                return Some(local_dt);
            }
        }
    }
    None
}

pub fn parse_srum_csv(csv_content: &str, max_days_back: i64) -> SrumParseResult {
    let lines: Vec<&str> = csv_content
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() < 2 {
        return SrumParseResult {
            records: Vec::new(),
            row_count: 0,
            has_energy_mj: false,
        };
    }

    let headers: Vec<String> = split_csv_line(lines[0])
        .into_iter()
        .map(|h| {
            h.to_lowercase()
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .collect()
        })
        .collect();

    let find_col = |cands: &[&str]| -> Option<usize> {
        headers
            .iter()
            .position(|h| cands.iter().any(|c| h == c || h.contains(c)))
    };

    let Some(app_idx) = find_col(&["appid", "application", "appname"]) else {
        return SrumParseResult {
            records: Vec::new(),
            row_count: 0,
            has_energy_mj: false,
        };
    };
    let Some(time_idx) = find_col(&["timestamp", "time"]) else {
        return SrumParseResult {
            records: Vec::new(),
            row_count: 0,
            has_energy_mj: false,
        };
    };

    let total_e_idx = find_col(&["totalenergyconsumption", "totalenergy"]);
    let cpu_e_idx = find_col(&["cpuenergyconsumption", "cpuenergy"]);
    let fg_idx = find_col(&["foreground", "isinforeground"]);
    let face_idx = find_col(&["facetime", "activeduration", "duration"]);

    let cutoff_ms = Local::now().timestamp_millis() - max_days_back * 86_400_000;
    let mut records = Vec::new();
    let mut has_energy_mj = false;

    for line in &lines[1..] {
        let cols = split_csv_line(line);
        if cols.len() <= app_idx.max(time_idx) {
            continue;
        }
        let Some(dt) = parse_srum_timestamp(&cols[time_idx]) else {
            continue;
        };
        if dt.timestamp_millis() < cutoff_ms {
            continue;
        }
        let Some(id) = canonicalize_app_identity(&cols[app_idx], None, None) else {
            continue;
        };

        let total_mj = total_e_idx
            .and_then(|i| cols.get(i))
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(0.0);
        let cpu_mj = cpu_e_idx
            .and_then(|i| cols.get(i))
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(0.0);
        if total_mj > 0.0 || cpu_mj > 0.0 {
            has_energy_mj = true;
        }

        let is_fg = fg_idx
            .and_then(|i| cols.get(i))
            .map(|s| s == "1" || s.eq_ignore_ascii_case("true"))
            .unwrap_or(false);

        let active_sec = if let Some(raw_dur) = face_idx
            .and_then(|i| cols.get(i))
            .and_then(|s| s.parse::<f64>().ok())
        {
            if raw_dur > 1e8 {
                (raw_dur / 1e7).min(3600.0)
            } else if raw_dur > 3600.0 {
                (raw_dur / 1000.0).min(3600.0)
            } else {
                raw_dur.max(0.0)
            }
        } else if is_fg {
            300.0
        } else {
            0.0
        };

        records.push(SrumAppHourRecord {
            date: dt.format("%Y-%m-%d").to_string(),
            hour: dt.hour(),
            app_key: id.app_key,
            name: id.name,
            exe_name: id.exe_name,
            energy_kwh: if total_mj > 0.0 {
                total_mj / 3_600_000_000.0
            } else {
                0.0
            },
            cpu_energy_kwh: if cpu_mj > 0.0 {
                cpu_mj / 3_600_000_000.0
            } else {
                0.0
            },
            active_sec,
            is_foreground: is_fg,
            category: Some(id.category),
        });
    }

    SrumParseResult {
        records,
        row_count: lines.len() - 1,
        has_energy_mj,
    }
}

/// Runs Microsoft's signed `powercfg.exe /srumutil /output <tmp.csv> /csv` via Windows UAC.
#[cfg(target_os = "windows")]
pub fn run_elevated_srum_export() -> Result<SrumParseResult, String> {
    let tmp_csv = std::env::temp_dir().join(format!(
        "wattpulse-srum-{}.csv",
        Local::now().timestamp_millis()
    ));
    let tmp_str = tmp_csv.to_string_lossy().replace('\'', "''");
    let ps_cmd = format!(
        "$p = Start-Process -FilePath 'powercfg.exe' -ArgumentList '/srumutil','/output','{}','/csv' -Verb RunAs -WindowStyle Hidden -PassThru -Wait; exit $p.ExitCode",
        tmp_str
    );

    let _ = Command::new("powershell.exe")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps_cmd])
        .creation_flags(CREATE_NO_WINDOW)
        .status();

    let res = if tmp_csv.exists() {
        match fs::read_to_string(&tmp_csv) {
            Ok(content) if !content.trim().is_empty() => Ok(parse_srum_csv(&content, 30)),
            _ => Err("Windows không xuất được tệp SRUM CSV.".into()),
        }
    } else {
        Err("Bạn đã hủy quyền Quản trị viên (UAC) hoặc Windows SRUM không trả dữ liệu.".into())
    };

    let _ = fs::remove_file(&tmp_csv);
    res
}

/// Fast zero-Admin 30-day PC ON/OFF session backfill using Windows System Event Log (`wevtutil`).
#[cfg(target_os = "windows")]
pub fn collect_windows_eventlog_backfill(days_back: i64) -> WindowsBackfillPayload {
    let now = Local::now();
    let now_ms = now.timestamp_millis();
    let lookback_ms = days_back.clamp(1, 30) * 86_400_000;

    // Query System log strictly by official Windows Boot/Shutdown/Sleep/Wake providers.
    // Note: Omit Kernel-Power EventID 107 because Windows logs 107 within 2s of EventID 42 during sleep transition;
    // true wake timestamps come from Power-Troubleshooter EventID=1, EventLog 6005, and Kernel-Power 507.
    let xpath = format!(
        "*[System[((Provider[@Name='EventLog'] and (EventID=6005 or EventID=6006 or EventID=6008)) or (Provider[@Name='Microsoft-Windows-Kernel-Power'] and (EventID=42 or EventID=506 or EventID=507)) or (Provider[@Name='Microsoft-Windows-Power-Troubleshooter'] and EventID=1)) and TimeCreated[timediff(@SystemTime) <= {}]]]",
        lookback_ms
    );

    let out = Command::new("wevtutil.exe")
        .args(["qe", "System", &format!("/q:{xpath}"), "/f:xml", "/rd:false"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    let mut events: Vec<(i64, bool)> = Vec::new(); // (ts_ms, is_on)
    if let Ok(output) = out {
        let text = String::from_utf8_lossy(&output.stdout);
        for chunk in text.split("<Event ").skip(1) {
            let ev_id = extract_xml_tag_num(chunk, "EventID");
            let time_str = extract_xml_attr(chunk, "SystemTime");
            if let (Some(id), Some(ts_str)) = (ev_id, time_str) {
                if let Ok(dt) = DateTime::parse_from_rfc3339(&ts_str) {
                    let is_on = matches!(id, 6005 | 1 | 507);
                    events.push((dt.timestamp_millis(), is_on));
                }
            }
        }
    }
    events.sort_by_key(|(ts, _)| *ts);

    let mut day_hours: HashMap<String, Vec<f64>> = HashMap::new();
    let mut session_start: Option<i64> = None;
    let mut session_count = 0usize;

    let mut add_interval = |start_ms: i64, end_ms: i64| {
        if end_ms <= start_ms {
            return;
        }
        // Cap single unclosed event span to 18h to avoid inflating across unclean crashes
        let capped_end = end_ms.min(start_ms + 18 * 3_600_000);
        let mut cursor = start_ms;
        while cursor < capped_end {
            let dt = Local
                .timestamp_millis_opt(cursor)
                .single()
                .unwrap_or(now);
            let next_hour_ms = ((cursor / 3_600_000) + 1) * 3_600_000;
            let seg_end = capped_end.min(next_hour_ms);
            let sec = ((seg_end - cursor) as f64 / 1000.0).max(0.0);
            let date_key = dt.format("%Y-%m-%d").to_string();
            let h = dt.hour().min(23) as usize;
            let arr = day_hours.entry(date_key).or_insert_with(|| vec![0.0; 24]);
            arr[h] = (arr[h] + sec).min(3600.0);
            cursor = seg_end;
        }
    };

    for (ts, is_on) in events {
        if is_on {
            if session_start.is_none() {
                session_start = Some(ts);
                session_count += 1;
            }
        } else if let Some(st) = session_start.take() {
            add_interval(st, ts);
        }
    }
    if let Some(st) = session_start {
        add_interval(st, now_ms);
    }

    let mut days: Vec<WindowsBackfillDay> = day_hours
        .into_iter()
        .map(|(date, hour_active_sec)| WindowsBackfillDay {
            date,
            hour_active_sec,
        })
        .collect();
    days.sort_by(|a, b| a.date.cmp(&b.date));

    WindowsBackfillPayload {
        generated_at: now_ms,
        session_count,
        days,
        app_icons: HashMap::new(),
    }
}

#[cfg(target_os = "windows")]
fn extract_xml_tag_num(s: &str, tag: &str) -> Option<u32> {
    let open = format!("<{tag}");
    let start = s.find(&open)?;
    let after_open = &s[start..];
    let gt = after_open.find('>')?;
    let val_start = &after_open[gt + 1..];
    let end = val_start.find('<')?;
    val_start[..end].trim().parse::<u32>().ok()
}

#[cfg(target_os = "windows")]
fn extract_xml_attr(s: &str, attr: &str) -> Option<String> {
    let pat = format!("{attr}='");
    if let Some(idx) = s.find(&pat) {
        let rest = &s[idx + pat.len()..];
        let end = rest.find('\'')?;
        return Some(rest[..end].to_string());
    }
    let pat2 = format!("{attr}=\"");
    let idx = s.find(&pat2)?;
    let rest = &s[idx + pat2.len()..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

#[cfg(not(target_os = "windows"))]
pub fn run_elevated_srum_export() -> Result<SrumParseResult, String> {
    Err("Đồng bộ SRUM chỉ hỗ trợ trên Windows. Trên Linux/macOS, WattPulse tự ghi lịch sử trực tiếp theo thời gian thực.".into())
}

#[cfg(not(target_os = "windows"))]
pub fn collect_windows_eventlog_backfill(_days_back: i64) -> WindowsBackfillPayload {
    WindowsBackfillPayload {
        generated_at: Local::now().timestamp_millis(),
        session_count: 0,
        days: Vec::new(),
        app_icons: HashMap::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_srum_csv_and_drops_unknown_emi() {
        let now_str = Local::now().format("%Y-%m-%d:%H:00:00").to_string();
        let csv = format!(
            "AppId,Timestamp,TotalEnergyConsumption,CPUEnergyConsumption,Foreground\n\
             Unknown,{now_str},5000000,5000000,1\n\
             EMI,{now_str},9000000,9000000,0\n\
             \\Device\\HarddiskVolume3\\Games\\b1-Win64-Shipping.exe,{now_str},360000000,180000000,1\n"
        );
        let parsed = parse_srum_csv(&csv, 30);
        assert!(parsed.has_energy_mj);
        assert_eq!(parsed.records.len(), 1);
        assert_eq!(parsed.records[0].app_key, "black-myth-wukong");
        assert!((parsed.records[0].energy_kwh - 0.1).abs() < 0.0001);
    }
}

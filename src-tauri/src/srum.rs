use chrono::{DateTime, Local, NaiveDateTime, TimeZone, Timelike};
use std::collections::HashMap;
#[cfg(target_os = "windows")]
use std::fs;
#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
#[cfg(target_os = "windows")]
use std::process::Command;

use crate::app_catalog::canonicalize_app_identity;
use crate::sleep::SleepState;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowsSleepInterval {
    pub start_ms: i64,
    pub end_ms: i64,
    pub state: SleepState,
    pub ac_online: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct WindowsPowerEvent {
    pub ts_ms: i64,
    pub event_id: u32,
    /// For Kernel-Power EventID 42: EffectiveState (fallback TargetState). 4 = S3, 5 = S4 Hibernate.
    pub sleep_target_state: Option<u32>,
    /// For Kernel-Power EventID 105: AcOnline boolean.
    pub ac_online: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct WindowsBackfillDay {
    pub date: String,
    pub hour_active_sec: Vec<f64>,
    pub hour_sleep_s3_ac_sec: Vec<f64>,
    pub hour_sleep_s0ix_ac_sec: Vec<f64>,
    pub hour_sleep_batt_sec: Vec<f64>,
}

#[derive(Debug, Clone)]
pub struct WindowsBackfillPayload {
    pub generated_at: i64,
    pub session_count: usize,
    pub sleep_session_count: usize,
    pub days: Vec<WindowsBackfillDay>,
    pub sleep_intervals: Vec<WindowsSleepInterval>,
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
    let face_is_facetime = face_idx
        .and_then(|i| headers.get(i))
        .map(|h| h.contains("facetime"))
        .unwrap_or(false);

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
            if !raw_dur.is_finite() || raw_dur <= 0.0 {
                0.0
            } else if face_is_facetime && raw_dur > 3600.0 {
                // Windows SRUM FaceTime is stored in 100-nanosecond ticks (1e7 ticks/sec)
                (raw_dur / 1e7).min(3600.0)
            } else if raw_dur > 3_600_000.0 {
                (raw_dur / 1e7).min(3600.0)
            } else if raw_dur > 3600.0 {
                (raw_dur / 1000.0).min(3600.0)
            } else {
                raw_dur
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

/// Fast zero-Admin 30-day PC ON/OFF & Sleep/Hibernate session backfill using Windows System Event Log (`wevtutil`).
#[cfg(target_os = "windows")]
pub fn collect_windows_eventlog_backfill(
    days_back: i64,
    default_ac_online: bool,
) -> WindowsBackfillPayload {
    let now = Local::now();
    let now_ms = now.timestamp_millis();
    let lookback_ms = days_back.clamp(1, 30) * 86_400_000;

    // Query System log strictly by official Windows Boot/Shutdown/Sleep/Wake/AC-Switch providers:
    // - EventLog 6005 (boot), 6006 (clean shutdown)
    // - Kernel-Power 42 (S3 Sleep [EffectiveState=4] or S4 Hibernate [EffectiveState=5])
    // - Kernel-Power 105 (Power source switch: AcOnline true/false)
    // - Kernel-Power 506 (Modern Standby S0ix enter), 507 (Modern Standby S0ix exit)
    // - Power-Troubleshooter 1 (S3/S4 wake)
    // Note: Omit Kernel-Power 107 and EventLog 6008 (emitted at NEXT boot after power loss).
    let xpath = format!(
        "*[System[((Provider[@Name='EventLog'] and (EventID=6005 or EventID=6006)) or (Provider[@Name='Microsoft-Windows-Kernel-Power'] and (EventID=42 or EventID=105 or EventID=506 or EventID=507)) or (Provider[@Name='Microsoft-Windows-Power-Troubleshooter'] and EventID=1)) and TimeCreated[timediff(@SystemTime) <= {}]]]",
        lookback_ms
    );

    let out = Command::new("wevtutil.exe")
        .args(["qe", "System", &format!("/q:{xpath}"), "/f:xml", "/rd:false"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    let mut events: Vec<WindowsPowerEvent> = Vec::new();
    if let Ok(output) = out {
        let text = String::from_utf8_lossy(&output.stdout);
        for chunk in text.split("<Event ").skip(1) {
            let ev_id = extract_xml_tag_num(chunk, "EventID");
            let time_str = extract_xml_attr(chunk, "SystemTime");
            if let (Some(id), Some(ts_str)) = (ev_id, time_str) {
                if let Ok(dt) = DateTime::parse_from_rfc3339(&ts_str) {
                    let sleep_target_state = if id == 42 {
                        extract_event_data_field(chunk, "EffectiveState")
                            .and_then(|v| v.parse::<u32>().ok())
                            .or_else(|| {
                                extract_event_data_field(chunk, "TargetState")
                                    .and_then(|v| v.parse::<u32>().ok())
                            })
                    } else {
                        None
                    };
                    let ac_online = if id == 105 {
                        extract_event_data_field(chunk, "AcOnline").and_then(|v| {
                            match v.trim().to_ascii_lowercase().as_str() {
                                "true" | "1" => Some(true),
                                "false" | "0" => Some(false),
                                _ => None,
                            }
                        })
                    } else {
                        None
                    };
                    events.push(WindowsPowerEvent {
                        ts_ms: dt.timestamp_millis(),
                        event_id: id,
                        sleep_target_state,
                        ac_online,
                    });
                }
            }
        }
    }
    let (days, session_count, sleep_session_count, sleep_intervals) =
        build_backfill_days_from_events(&mut events, now_ms, default_ac_online);

    WindowsBackfillPayload {
        generated_at: now_ms,
        session_count,
        sleep_session_count,
        days,
        sleep_intervals,
        app_icons: HashMap::new(),
    }
}

/// Resolves a monotonic UTC epoch-ms timestamp to local time safely across DST fall-back
/// ambiguous hours (never corrupting historical timestamps to `fallback_now`).
fn resolve_local_dt(cursor_ms: i64, fallback_now: DateTime<Local>) -> DateTime<Local> {
    let res = Local.timestamp_millis_opt(cursor_ms);
    res.earliest()
        .or_else(|| res.latest())
        .unwrap_or(fallback_now)
}

fn next_local_hour_boundary_ms(
    cursor_ms: i64,
    fallback_now: DateTime<Local>,
) -> (DateTime<Local>, i64) {
    let dt = resolve_local_dt(cursor_ms, fallback_now);
    let sec_past_hour = (dt.minute() as i64) * 60 + (dt.second() as i64);
    let ms_past_hour = sec_past_hour * 1000 + (dt.timestamp_subsec_millis() as i64);
    let remaining_ms = (3_600_000 - ms_past_hour).clamp(1, 3_600_000);
    (dt, cursor_ms + remaining_ms)
}

#[derive(Default)]
struct DayHourAcc {
    active_sec: Vec<f64>,
    sleep_s3_ac_sec: Vec<f64>,
    sleep_s0ix_ac_sec: Vec<f64>,
    sleep_batt_sec: Vec<f64>,
}

impl DayHourAcc {
    fn new() -> Self {
        Self {
            active_sec: vec![0.0; 24],
            sleep_s3_ac_sec: vec![0.0; 24],
            sleep_s0ix_ac_sec: vec![0.0; 24],
            sleep_batt_sec: vec![0.0; 24],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PowerMachineState {
    Off,
    Active(i64),
    Sleep {
        start_ms: i64,
        state: SleepState,
        ac_online: bool,
    },
    Hibernate,
}

const MAX_ACTIVE_SPAN_HOURS: i64 = 18;
const MAX_CRASH_ACTIVE_SPAN_HOURS: i64 = 2;
const MAX_SLEEP_SPAN_HOURS: i64 = 168; // 7 days

fn build_backfill_days_from_events(
    events: &mut [WindowsPowerEvent],
    now_ms: i64,
    default_ac_online: bool,
) -> (Vec<WindowsBackfillDay>, usize, usize, Vec<WindowsSleepInterval>) {
    events.sort_by_key(|e| e.ts_ms);
    let now = Local::now();
    let mut day_hours: HashMap<String, DayHourAcc> = HashMap::new();
    let mut machine = PowerMachineState::Off;
    let mut current_ac = default_ac_online;
    let mut session_count = 0usize;
    let mut sleep_session_count = 0usize;
    let mut pending_sleep_segments: Vec<WindowsSleepInterval> = Vec::new();
    let mut committed_sleep_intervals: Vec<WindowsSleepInterval> = Vec::new();

    let add_active_interval = |day_hours: &mut HashMap<String, DayHourAcc>,
                               start_ms: i64,
                               end_ms: i64,
                               max_span_hours: i64| {
        if end_ms <= start_ms {
            return;
        }
        let capped_end = end_ms.min(start_ms + max_span_hours * 3_600_000);
        let mut cursor = start_ms;
        while cursor < capped_end {
            let (dt, next_hour_ms) = next_local_hour_boundary_ms(cursor, now);
            let seg_end = capped_end.min(next_hour_ms);
            let sec = ((seg_end - cursor) as f64 / 1000.0).max(0.0);
            let date_key = dt.format("%Y-%m-%d").to_string();
            let h = dt.hour().min(23) as usize;
            let entry = day_hours.entry(date_key).or_insert_with(DayHourAcc::new);
            entry.active_sec[h] = (entry.active_sec[h] + sec).min(3600.0);
            cursor = seg_end;
        }
    };

    let commit_sleep_segments = |day_hours: &mut HashMap<String, DayHourAcc>,
                                 committed: &mut Vec<WindowsSleepInterval>,
                                 segments: &mut Vec<WindowsSleepInterval>|
     -> bool {
        if segments.is_empty() {
            return false;
        }
        let session_start = segments[0].start_ms;
        let max_end = session_start + MAX_SLEEP_SPAN_HOURS * 3_600_000;
        let mut any_committed = false;

        for seg in segments.drain(..) {
            if seg.state == SleepState::S4 || seg.end_ms <= seg.start_ms || seg.start_ms >= max_end {
                continue;
            }
            let capped_end = seg.end_ms.min(max_end);
            if capped_end <= seg.start_ms {
                continue;
            }
            committed.push(WindowsSleepInterval {
                start_ms: seg.start_ms,
                end_ms: capped_end,
                state: seg.state,
                ac_online: seg.ac_online,
            });
            any_committed = true;

            let mut cursor = seg.start_ms;
            while cursor < capped_end {
                let (dt, next_hour_ms) = next_local_hour_boundary_ms(cursor, now);
                let slice_end = capped_end.min(next_hour_ms);
                let sec = ((slice_end - cursor) as f64 / 1000.0).max(0.0);
                let date_key = dt.format("%Y-%m-%d").to_string();
                let h = dt.hour().min(23) as usize;
                let entry = day_hours.entry(date_key).or_insert_with(DayHourAcc::new);
                if !seg.ac_online {
                    entry.sleep_batt_sec[h] = (entry.sleep_batt_sec[h] + sec).min(3600.0);
                } else if seg.state == SleepState::S0ix {
                    entry.sleep_s0ix_ac_sec[h] = (entry.sleep_s0ix_ac_sec[h] + sec).min(3600.0);
                } else {
                    entry.sleep_s3_ac_sec[h] = (entry.sleep_s3_ac_sec[h] + sec).min(3600.0);
                }
                cursor = slice_end;
            }
        }
        any_committed
    };

    for &ev in events.iter() {
        let ts = ev.ts_ms;
        let id = ev.event_id;
        // Ignore EventLog 6008 (unexpected shutdown notice emitted at the NEXT boot)
        if id == 6008 {
            continue;
        }

        // Power source change (AC <-> Battery)
        if id == 105 {
            if let Some(new_ac) = ev.ac_online {
                if let PowerMachineState::Sleep {
                    start_ms,
                    state,
                    ac_online,
                } = machine
                {
                    if new_ac != ac_online {
                        if ts > start_ms {
                            pending_sleep_segments.push(WindowsSleepInterval {
                                start_ms,
                                end_ms: ts,
                                state,
                                ac_online,
                            });
                        }
                        machine = PowerMachineState::Sleep {
                            start_ms: ts,
                            state,
                            ac_online: new_ac,
                        };
                    }
                }
                current_ac = new_ac;
            }
            continue;
        }

        match id {
            // Cold Boot (6005)
            6005 => {
                match machine {
                    PowerMachineState::Active(prev_st) => {
                        if ts > prev_st + 60_000 {
                            add_active_interval(&mut day_hours, prev_st, ts, MAX_CRASH_ACTIVE_SPAN_HOURS);
                            machine = PowerMachineState::Active(ts);
                            session_count += 1;
                        }
                    }
                    PowerMachineState::Sleep { .. } => {
                        // Orphaned sleep -> cold boot without wake event (power cut / PSU switched off).
                        // Discard unverified sleep segments so we never bill days of power-off as sleep!
                        pending_sleep_segments.clear();
                        machine = PowerMachineState::Active(ts);
                        session_count += 1;
                    }
                    PowerMachineState::Off | PowerMachineState::Hibernate => {
                        pending_sleep_segments.clear();
                        machine = PowerMachineState::Active(ts);
                        session_count += 1;
                    }
                }
            }
            // Verified Wake from S3/S4 (1) or Modern Standby Exit (507)
            1 | 507 => {
                match machine {
                    PowerMachineState::Sleep {
                        start_ms,
                        state,
                        ac_online,
                    } => {
                        if ts > start_ms {
                            pending_sleep_segments.push(WindowsSleepInterval {
                                start_ms,
                                end_ms: ts,
                                state,
                                ac_online,
                            });
                        }
                        if commit_sleep_segments(
                            &mut day_hours,
                            &mut committed_sleep_intervals,
                            &mut pending_sleep_segments,
                        ) {
                            sleep_session_count += 1;
                        }
                        machine = PowerMachineState::Active(ts);
                        session_count += 1;
                    }
                    PowerMachineState::Hibernate | PowerMachineState::Off => {
                        pending_sleep_segments.clear();
                        machine = PowerMachineState::Active(ts);
                        session_count += 1;
                    }
                    PowerMachineState::Active(prev_st) => {
                        if ts > prev_st + 60_000 {
                            add_active_interval(&mut day_hours, prev_st, ts, MAX_CRASH_ACTIVE_SPAN_HOURS);
                            machine = PowerMachineState::Active(ts);
                            session_count += 1;
                        }
                    }
                }
            }
            // Kernel-Power 42: S3 Sleep (state 4) OR S4 Hibernate (state 5)
            42 => {
                let is_hibernate = ev.sleep_target_state == Some(5);
                if is_hibernate {
                    match machine {
                        PowerMachineState::Active(st) => {
                            add_active_interval(&mut day_hours, st, ts, MAX_ACTIVE_SPAN_HOURS);
                        }
                        PowerMachineState::Sleep {
                            start_ms,
                            state,
                            ac_online,
                        } => {
                            // Modern Standby / S3 Doze-to-Hibernate: commit sleep up to `ts`,
                            // then enter 0W S4 Hibernate!
                            if ts > start_ms {
                                pending_sleep_segments.push(WindowsSleepInterval {
                                    start_ms,
                                    end_ms: ts,
                                    state,
                                    ac_online,
                                });
                            }
                            if commit_sleep_segments(
                                &mut day_hours,
                                &mut committed_sleep_intervals,
                                &mut pending_sleep_segments,
                            ) {
                                sleep_session_count += 1;
                            }
                        }
                        PowerMachineState::Off | PowerMachineState::Hibernate => {}
                    }
                    pending_sleep_segments.clear();
                    machine = PowerMachineState::Hibernate;
                } else {
                    // S3 Sleep (EffectiveState=4 or unspecified legacy)
                    if let PowerMachineState::Active(st) = machine {
                        add_active_interval(&mut day_hours, st, ts, MAX_ACTIVE_SPAN_HOURS);
                    }
                    pending_sleep_segments.clear();
                    machine = PowerMachineState::Sleep {
                        start_ms: ts,
                        state: SleepState::S3,
                        ac_online: current_ac,
                    };
                }
            }
            // Modern Standby S0ix Enter (506)
            506 => {
                if let PowerMachineState::Active(st) = machine {
                    add_active_interval(&mut day_hours, st, ts, MAX_ACTIVE_SPAN_HOURS);
                }
                pending_sleep_segments.clear();
                machine = PowerMachineState::Sleep {
                    start_ms: ts,
                    state: SleepState::S0ix,
                    ac_online: current_ac,
                };
            }
            // Clean Shutdown (6006)
            6006 => {
                if let PowerMachineState::Active(st) = machine {
                    add_active_interval(&mut day_hours, st, ts, MAX_ACTIVE_SPAN_HOURS);
                }
                pending_sleep_segments.clear();
                machine = PowerMachineState::Off;
            }
            _ => {}
        }
    }

    // Close currently active session up to now_ms (never commit unclosed sleep)
    if let PowerMachineState::Active(st) = machine {
        add_active_interval(&mut day_hours, st, now_ms, MAX_ACTIVE_SPAN_HOURS);
    }

    let mut days: Vec<WindowsBackfillDay> = day_hours
        .into_iter()
        .map(|(date, acc)| WindowsBackfillDay {
            date,
            hour_active_sec: acc.active_sec,
            hour_sleep_s3_ac_sec: acc.sleep_s3_ac_sec,
            hour_sleep_s0ix_ac_sec: acc.sleep_s0ix_ac_sec,
            hour_sleep_batt_sec: acc.sleep_batt_sec,
        })
        .collect();
    days.sort_by(|a, b| a.date.cmp(&b.date));
    (days, session_count, sleep_session_count, committed_sleep_intervals)
}

#[cfg(target_os = "windows")]
pub fn extract_event_data_field(s: &str, field_name: &str) -> Option<String> {
    for quote in ['\'', '"'] {
        let pat = format!("Name={quote}{field_name}{quote}");
        if let Some(idx) = s.find(&pat) {
            let rest = &s[idx + pat.len()..];
            let gt = rest.find('>')?;
            let val_start = &rest[gt + 1..];
            let end = val_start.find('<')?;
            return Some(val_start[..end].trim().to_string());
        }
    }
    None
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
pub fn collect_windows_eventlog_backfill(
    _days_back: i64,
    _default_ac_online: bool,
) -> WindowsBackfillPayload {
    WindowsBackfillPayload {
        generated_at: Local::now().timestamp_millis(),
        session_count: 0,
        sleep_session_count: 0,
        days: Vec::new(),
        sleep_intervals: Vec::new(),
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

    #[test]
    fn parses_facetime_100ns_ticks_without_unit_cliff() {
        let now_str = Local::now().format("%Y-%m-%d:%H:00:00").to_string();
        // 50,000,000 * 100ns = 5.0 seconds (previously misparsed as 50,000 seconds -> clamped to 3600s!)
        let csv = format!(
            "AppId,Timestamp,FaceTime,Foreground\n\
             chrome.exe,{now_str},50000000,1\n"
        );
        let parsed = parse_srum_csv(&csv, 30);
        assert_eq!(parsed.records.len(), 1);
        assert!((parsed.records[0].active_sec - 5.0).abs() < 0.01);
    }

    fn ev(ts_ms: i64, event_id: u32) -> WindowsPowerEvent {
        WindowsPowerEvent {
            ts_ms,
            event_id,
            sleep_target_state: None,
            ac_online: None,
        }
    }

    #[test]
    fn eventlog_backfill_ignores_6008_and_caps_unclean_crash_sessions() {
        let base = Local::now().timestamp_millis() - 12 * 3_600_000;
        let mut events = vec![
            ev(base, 6005),                      // Boot 1
            ev(base + 10 * 3_600_000, 6008),     // Next-day boot notice of prior power loss (must NOT close at +10h)
            ev(base + 10 * 3_600_000 + 5000, 6005), // Boot 2
            ev(base + 11 * 3_600_000, 6006),     // Clean shutdown 1h later
        ];
        let (days, sessions, sleep_sessions, _) =
            build_backfill_days_from_events(&mut events, base + 12 * 3_600_000, true);
        let total_sec: f64 = days.iter().flat_map(|d| d.hour_active_sec.iter()).sum();
        assert_eq!(sessions, 2);
        assert_eq!(sleep_sessions, 0);
        // Orphaned session 1 capped at 2h (7200s) + clean session 2 (3595s) ≈ 10795s (NOT 10h + 1h!)
        assert!(total_sec > 10_000.0 && total_sec < 11_000.0, "got {total_sec}s");
    }

    #[test]
    fn eventlog_distinguishes_s3_s0ix_hibernate_doze_orphaned_boot_and_ac_switch() {
        let base = Local::now().timestamp_millis() - 24 * 3_600_000;
        let mut events = vec![
            ev(base, 6005), // Boot active
            // 1. S3 Sleep (EffectiveState=4) for 2h -> Wake (1)
            WindowsPowerEvent {
                ts_ms: base + 1 * 3_600_000,
                event_id: 42,
                sleep_target_state: Some(4),
                ac_online: None,
            },
            ev(base + 3 * 3_600_000, 1),
            // 2. S4 Hibernate (EffectiveState=5) for 4h -> Wake (1): must record 0s sleep!
            WindowsPowerEvent {
                ts_ms: base + 4 * 3_600_000,
                event_id: 42,
                sleep_target_state: Some(5),
                ac_online: None,
            },
            ev(base + 8 * 3_600_000, 1),
            // 3. Modern Standby Doze-to-Hibernate: 506 -> 105(battery) -> 42(5) -> 1
            // 1h S0ix on AC, then 1h S0ix on battery, then 3h Hibernate (0W)
            ev(base + 9 * 3_600_000, 506),
            WindowsPowerEvent {
                ts_ms: base + 10 * 3_600_000,
                event_id: 105,
                sleep_target_state: None,
                ac_online: Some(false),
            },
            WindowsPowerEvent {
                ts_ms: base + 11 * 3_600_000,
                event_id: 42,
                sleep_target_state: Some(5),
                ac_online: None,
            },
            ev(base + 14 * 3_600_000, 1),
            // 4. Orphaned S3 -> Cold Boot (6005 without wake): must record 0s sleep!
            WindowsPowerEvent {
                ts_ms: base + 15 * 3_600_000,
                event_id: 105,
                sleep_target_state: None,
                ac_online: Some(true),
            },
            WindowsPowerEvent {
                ts_ms: base + 15 * 3_600_000 + 1000,
                event_id: 42,
                sleep_target_state: Some(4),
                ac_online: None,
            },
            ev(base + 22 * 3_600_000, 6005),
            ev(base + 23 * 3_600_000, 6006),
        ];

        let (days, _, sleep_sessions, intervals) =
            build_backfill_days_from_events(&mut events, base + 24 * 3_600_000, true);
        let s3_ac: f64 = days.iter().flat_map(|d| d.hour_sleep_s3_ac_sec.iter()).sum();
        let s0ix_ac: f64 = days.iter().flat_map(|d| d.hour_sleep_s0ix_ac_sec.iter()).sum();
        let batt_slp: f64 = days.iter().flat_map(|d| d.hour_sleep_batt_sec.iter()).sum();

        assert_eq!(sleep_sessions, 2);
        assert_eq!(intervals.len(), 3); // 2h S3 AC + 1h S0ix AC + 1h S0ix Batt
        assert!((s3_ac - 7200.0).abs() < 2.0, "expected ~7200s S3 AC, got {s3_ac}");
        assert!((s0ix_ac - 3600.0).abs() < 2.0, "expected ~3600s S0ix AC, got {s0ix_ac}");
        assert!((batt_slp - 3600.0).abs() < 2.0, "expected ~3600s Batt sleep, got {batt_slp}");
    }
}

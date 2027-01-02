//! Pure domain engine and finite state machine for WattPulse Plan v2
//! (Smart Display Keep-Awake & Staged Power Idle).
//!
//! Strict library purity: imports ONLY `crate::app_catalog`, `crate::types`, `chrono`, and `std`
//! so `--lib` math guardrail tests compile identically and execute without OS side effects.

use chrono::{Datelike, Local, TimeZone, Timelike};
use std::collections::HashSet;

use crate::app_catalog::canonicalize_app_identity;
use crate::types::{
    AppLiveMetric, AppMediaActivitySample, AppStageOverride, DerivedStageTimeline,
    IdleAutomationLiveStatus, IdleAutomationPolicy, IdleBlockerItem, IdleProfileSet,
    KeepAwakeAppRule, KeepAwakeSchedule, PendingPowerCountdown, PowerAutomationSettings,
    RawSensorTick, SleepToShutdownCapability, StageProfileConfig,
};

pub const MIN_STAGE_MINUTES: u32 = 1;
pub const MAX_STAGE_MINUTES: u32 = 1440;
pub const SLEEP_COUNTDOWN_SEC: u64 = 60;
pub const SHUTDOWN_COUNTDOWN_SEC: u64 = 120;
pub const DEFAULT_SNOOZE_MIN: u32 = 15;
pub const AMBIGUOUS_WORKLOAD_HOLD_MS: i64 = 120_000;
pub const WAKE_GAP_MS: i64 = 25_000;
pub const CLOCK_BACKWARD_JUMP_MS: i64 = -5_000;
pub const AUDIO_PEAK_THRESHOLD: f32 = 0.0005;
pub const VIDEO_DECODE_THRESHOLD_PCT: f64 = 3.0;
// Foreground game display protection thresholds.
// Limitation: CPU and 3D utilization counters cannot reliably distinguish an animated
// pause/lobby/character menu from active gameplay or hands-off auto-battle. Do not
// blindly cap duration or retune these thresholds without captured idle-vs-battle traces.
const GAME_DISPLAY_ENTRY_PCT: f64 = 3.0;
const GAME_DISPLAY_SUSTAIN_PCT: f64 = 1.5;
const GAME_DISPLAY_GRACE_MS: i64 = 12_000;

#[derive(Debug, Clone)]
struct ActiveGameSample {
    app_key: String,
    pid: u32,
    creation_filetime: u64,
    last_ms: i64,
}

fn has_explicit_foreground_override(policy: &IdleAutomationPolicy, fg_app_key: &str) -> bool {
    let fg = fg_app_key.trim();
    !fg.is_empty()
        && policy
            .app_overrides
            .iter()
            .any(|o| o.enabled && o.app_key.trim().eq_ignore_ascii_case(fg))
}
pub const NONFORCED_SHUTDOWN_COMMAND_PREVIEW: &str = "shutdown.exe /s /t 0";
pub const DISPLAY_OFF_CONFIRMATION_UNAVAILABLE: &str = "unsupported_display_off_confirmation";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeepAwakeWindowEval {
    pub active: bool,
    pub active_until_ms: Option<i64>,
    pub remaining_sec: u64,
    pub matched_schedule_names: Vec<String>,
    pub oneshot_active: bool,
    pub oneshot_label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedStageProfile {
    pub profile_id: String, // "default" | "game" | "render" | "ai" | "app-override"
    pub profile_label_vi: String,
    pub config: StageProfileConfig,
}

#[derive(Debug, Clone)]
pub struct SafetyDominanceInput<'a> {
    pub profile: &'a StageProfileConfig,
    pub keep_awake_window: &'a KeepAwakeWindowEval,
    pub keep_awake_apps: &'a [KeepAwakeAppRule],
    pub media_activity: &'a [AppMediaActivitySample],
    pub presentation_mode_active: bool,
    pub foreground_app_key: &'a str,
    pub apps: &'a [AppLiveMetric],
    pub gpu_video_encode_pct: f64,
    pub protect_unsaved_work: bool,
    pub block_on_ambiguous_workload: bool,
    pub unsaved_work_app_keys: &'a [String],
    pub ambiguous_workload_active: bool,
    pub ambiguous_workload_label: Option<&'a str>,
    pub ambiguous_workload_keys: &'a [String],
    pub manual_monitor_off_latched: bool,
    pub sleep_to_shutdown_capability: &'a SleepToShutdownCapability,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafetyEvaluation {
    pub allow_monitor_off: bool,
    pub allow_sleep: bool,
    pub allow_shutdown: bool,
    pub freeze_blocked_app_keys: Vec<String>,
    pub display_blockers: Vec<IdleBlockerItem>,
    pub system_blockers: Vec<IdleBlockerItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdleAction {
    None,
    TriggerMonitorOff,
    TriggerSleep,
    TriggerShutdownNonForced,
    NotifyCountdown {
        action: String,
        remaining_sec: u64,
        headline: String,
    },
}

#[derive(Debug, Clone)]
pub struct IdleTickOutput {
    pub status: IdleAutomationLiveStatus,
    pub actions: Vec<IdleAction>,
    pub keep_awake_required: bool,
    pub is_monitor_off_for_idle: bool,
    pub freeze_blocked_app_keys: Vec<String>,
    pub log_messages: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IdleStage {
    Active,
    KeepingAwake,
    CountingToMonitorOff,
    MonitorOffPendingConfirm,
    MonitorOffConfirmed,
    CountdownSleep,
    Sleeping,
    CountdownShutdown,
    ShutdownRequested,
    CompletedDryRun,
}

impl IdleStage {
    fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::KeepingAwake => "keeping_awake",
            Self::CountingToMonitorOff => "counting_to_monitor_off",
            Self::MonitorOffPendingConfirm => "monitor_off_pending_confirm",
            Self::MonitorOffConfirmed => "monitor_off_confirmed",
            Self::CountdownSleep => "countdown_sleep",
            Self::Sleeping => "sleeping",
            Self::CountdownShutdown => "countdown_shutdown",
            Self::ShutdownRequested => "active",
            Self::CompletedDryRun => "completed_dry_run",
        }
    }
}

pub fn clamp_stage_minutes(min: u32) -> u32 {
    min.clamp(MIN_STAGE_MINUTES, MAX_STAGE_MINUTES)
}

pub fn parse_hhmm_minutes(s: &str) -> Option<u32> {
    let trimmed = s.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() != 5 || bytes[2] != b':' {
        return None;
    }
    let hh = trimmed[0..2].parse::<u32>().ok()?;
    let mm = trimmed[3..5].parse::<u32>().ok()?;
    if hh >= 24 || mm >= 60 {
        return None;
    }
    Some(hh * 60 + mm)
}

pub fn prev_iso_weekday(w: u8) -> u8 {
    match w {
        1 => 7,
        2..=7 => w - 1,
        _ => 7,
    }
}

pub fn next_iso_weekday(w: u8) -> u8 {
    match w {
        1..=6 => w + 1,
        7 => 1,
        _ => 1,
    }
}

pub fn format_mm_ss(seconds: u64) -> String {
    let mins = seconds / 60;
    let secs = seconds % 60;
    format!("{mins:02}:{secs:02}")
}

pub fn format_hh_mm_local(epoch_ms: i64) -> String {
    Local
        .timestamp_millis_opt(epoch_ms)
        .single()
        .map(|dt| format!("{:02}:{:02}", dt.hour(), dt.minute()))
        .unwrap_or_else(|| "--:--".into())
}

pub fn local_weekday_and_sec(now_ms: i64) -> (u8, u32) {
    if let Some(dt) = Local.timestamp_millis_opt(now_ms).single() {
        let wd = dt.weekday().number_from_monday() as u8;
        let sec = dt.hour() * 3600 + dt.minute() * 60 + dt.second();
        (wd, sec)
    } else {
        let dt = Local::now();
        let wd = dt.weekday().number_from_monday() as u8;
        let sec = dt.hour() * 3600 + dt.minute() * 60 + dt.second();
        (wd, sec)
    }
}

pub fn is_schedule_active_at(
    schedule: &KeepAwakeSchedule,
    weekday_iso: u8,
    sec_of_day: u32,
) -> Option<u64> {
    if !schedule.enabled || schedule.days_of_week.is_empty() || !(1..=7).contains(&weekday_iso) {
        return None;
    }
    let start_min = parse_hhmm_minutes(&schedule.start_time)?;
    let end_min = parse_hhmm_minutes(&schedule.end_time)?;
    if start_min == end_min {
        return None;
    }
    let sec = sec_of_day.min(86_399);
    let start_sec = start_min * 60;
    let end_sec = end_min * 60;

    if start_sec < end_sec {
        if schedule.days_of_week.contains(&weekday_iso) && sec >= start_sec && sec < end_sec {
            return Some((end_sec - sec) as u64);
        }
        None
    } else {
        let prev_day = prev_iso_weekday(weekday_iso);
        if schedule.days_of_week.contains(&weekday_iso) && sec >= start_sec {
            Some((86_400 - sec + end_sec) as u64)
        } else if schedule.days_of_week.contains(&prev_day) && sec < end_sec {
            Some((end_sec - sec) as u64)
        } else {
            None
        }
    }
}

pub fn evaluate_keep_awake_union(
    schedules: &[KeepAwakeSchedule],
    one_shot_until_ms: Option<i64>,
    one_shot_label: Option<&str>,
    now_ms: i64,
    weekday_iso: u8,
    sec_of_day: u32,
) -> KeepAwakeWindowEval {
    let mut intervals: Vec<(i64, i64, String, bool)> = Vec::new();
    let sec_now = sec_of_day.min(86_399) as i64;
    let wd0 = if (1..=7).contains(&weekday_iso) {
        weekday_iso as i64
    } else {
        1
    };

    for sched in schedules {
        if !sched.enabled || sched.days_of_week.is_empty() {
            continue;
        }
        let (Some(start_min), Some(end_min)) = (
            parse_hhmm_minutes(&sched.start_time),
            parse_hhmm_minutes(&sched.end_time),
        ) else {
            continue;
        };
        if start_min == end_min {
            continue;
        }
        let dur_sec = if end_min > start_min {
            (end_min - start_min) as i64 * 60
        } else {
            (1440 - start_min + end_min) as i64 * 60
        };
        let sched_label = if sched.name.trim().is_empty() {
            format!("{}–{}", sched.start_time, sched.end_time)
        } else {
            sched.name.trim().to_string()
        };

        for day_offset in -1i64..=2 {
            let wd = ((wd0 - 1 + day_offset).rem_euclid(7) + 1) as u8;
            if sched.days_of_week.contains(&wd) {
                let start_rel = day_offset * 86_400 + start_min as i64 * 60 - sec_now;
                let end_rel = start_rel + dur_sec;
                if end_rel > 0 {
                    intervals.push((start_rel, end_rel, sched_label.clone(), false));
                }
            }
        }
    }

    let mut oneshot_active = false;
    let clean_oneshot_label = one_shot_label
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if let Some(until) = one_shot_until_ms {
        if until > now_ms {
            oneshot_active = true;
            let rem_sec = (until - now_ms + 999) / 1000;
            intervals.push((
                0,
                rem_sec.max(1),
                clean_oneshot_label
                    .clone()
                    .unwrap_or_else(|| "Giữ sáng nhanh".into()),
                true,
            ));
        }
    }

    if intervals.is_empty() {
        return KeepAwakeWindowEval {
            active: false,
            active_until_ms: None,
            remaining_sec: 0,
            matched_schedule_names: Vec::new(),
            oneshot_active: false,
            oneshot_label: None,
        };
    }

    intervals.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));

    let mut cur_start = intervals[0].0;
    let mut cur_end = intervals[0].1;
    let mut cur_names: Vec<String> = Vec::new();
    if !intervals[0].3 {
        cur_names.push(intervals[0].2.clone());
    }

    let finish_check = |s: i64, e: i64, names: &[String]| -> Option<KeepAwakeWindowEval> {
        if s <= 0 && e > 0 {
            let mut dedup = Vec::new();
            for n in names {
                if !dedup.contains(n) {
                    dedup.push(n.clone());
                }
            }
            Some(KeepAwakeWindowEval {
                active: true,
                active_until_ms: Some(now_ms + e * 1000),
                remaining_sec: e as u64,
                matched_schedule_names: dedup,
                oneshot_active,
                oneshot_label: if oneshot_active {
                    clean_oneshot_label.clone()
                } else {
                    None
                },
            })
        } else {
            None
        }
    };

    for item in intervals.iter().skip(1) {
        if item.0 <= cur_end {
            cur_end = cur_end.max(item.1);
            if !item.3 {
                cur_names.push(item.2.clone());
            }
        } else {
            if let Some(hit) = finish_check(cur_start, cur_end, &cur_names) {
                return hit;
            }
            cur_start = item.0;
            cur_end = item.1;
            cur_names.clear();
            if !item.3 {
                cur_names.push(item.2.clone());
            }
        }
    }

    if let Some(hit) = finish_check(cur_start, cur_end, &cur_names) {
        return hit;
    }

    KeepAwakeWindowEval {
        active: false,
        active_until_ms: None,
        remaining_sec: 0,
        matched_schedule_names: Vec::new(),
        oneshot_active: false,
        oneshot_label: None,
    }
}

pub fn compute_derived_timeline(
    profile: &StageProfileConfig,
    sleep_to_shutdown_supported: bool,
) -> DerivedStageTimeline {
    let t_mon = clamp_stage_minutes(profile.monitor_off_min);
    let t_slp = clamp_stage_minutes(profile.sleep_after_min);
    let t_shd = clamp_stage_minutes(profile.shutdown_after_min);

    let monitor_off_at_min = profile.monitor_off_enabled.then_some(t_mon);
    let sleep_at_min = profile
        .sleep_enabled
        .then_some(monitor_off_at_min.unwrap_or(0) + t_slp);

    let sleep_and_shutdown_blocked =
        profile.sleep_enabled && profile.shutdown_enabled && !sleep_to_shutdown_supported;
    let shutdown_allowed = profile.shutdown_enabled && !sleep_and_shutdown_blocked;
    let shutdown_at_min = shutdown_allowed
        .then_some(sleep_at_min.or(monitor_off_at_min).unwrap_or(0) + t_shd);

    let mut parts: Vec<String> = Vec::new();
    if let Some(m) = monitor_off_at_min {
        parts.push(format!("Tắt màn hình sau {m} phút"));
    }
    if let Some(s) = sleep_at_min {
        if monitor_off_at_min.is_some() {
            parts.push(format!("Ngủ sau +{t_slp} phút (tổng {s} phút)"));
        } else {
            parts.push(format!("Ngủ sau {s} phút"));
        }
    }
    if let Some(d) = shutdown_at_min {
        if sleep_at_min.is_some() || monitor_off_at_min.is_some() {
            parts.push(format!("Tắt máy sau +{t_shd} phút (tổng {d} phút)"));
        } else {
            parts.push(format!("Tắt máy sau {d} phút"));
        }
    } else if sleep_and_shutdown_blocked {
        parts.push(
            "Không thể bật Ngủ → Tắt máy trên máy này (hãy tắt Ngủ để dùng Bỏ qua Ngủ → Tắt máy)"
                .into(),
        );
    }

    let relative_summary_vi = if parts.is_empty() {
        "Không tự động tắt màn hình, ngủ hoặc tắt máy.".into()
    } else {
        parts.join(" → ")
    };

    DerivedStageTimeline {
        monitor_off_at_min,
        sleep_at_min,
        shutdown_at_min,
        relative_summary_vi,
    }
}

pub fn is_ai_workload_key(raw: &str) -> bool {
    let low = raw.trim().to_lowercase();
    matches!(
        low.as_str(),
        "ollama"
            | "ollama_llama_server"
            | "llama-server"
            | "lm-studio"
            | "lm studio"
            | "comfyui"
            | "koboldcpp"
            | "text-generation-webui"
            | "automatic1111"
            | "stable-diffusion"
            | "whisper"
            | "vllm"
            | "sglang"
            | "tritonserver"
    )
}

pub fn is_explicit_headless_render_or_ai_key(raw: &str) -> bool {
    let low = raw.trim().to_lowercase();
    is_ai_workload_key(&low)
        || matches!(
            low.as_str(),
            "ffmpeg" | "handbrakecli" | "handbrake" | "mediaencoder" | "adobe media encoder"
        )
}

pub fn is_unsaved_work_app_key(app_key: &str, extra_keys: &[String]) -> bool {
    let low = app_key.trim().to_lowercase();
    if low.is_empty() {
        return false;
    }
    if matches!(
        low.as_str(),
        "winword"
            | "excel"
            | "powerpnt"
            | "notepad"
            | "notepad++"
            | "vscode"
            | "antigravity"
            | "cursor"
            | "windsurf"
            | "photoshop"
            | "premiere"
            | "after-effects"
            | "davinci-resolve"
            | "blender"
            | "unity"
            | "unreal-editor"
            | "obsidian"
            | "soffice"
            | "gimp"
            | "krita"
            | "figma"
            | "canva"
            | "audacity"
            | "illustrator"
            | "indesign"
            | "roblox-studio"
    ) {
        return true;
    }
    extra_keys.iter().any(|k| k.trim().eq_ignore_ascii_case(&low))
}

fn app_is_game(app_key: &str, apps: &[AppLiveMetric]) -> bool {
    if let Some(a) = apps.iter().find(|a| a.app_key.eq_ignore_ascii_case(app_key)) {
        if a.category.as_deref() == Some("game") {
            return true;
        }
        if canonicalize_app_identity(&a.app_key, Some(&a.name), Some(&a.exe_name))
            .map(|c| c.is_game)
            .unwrap_or(false)
        {
            return true;
        }
    }
    canonicalize_app_identity(app_key, None, None)
        .map(|c| c.is_game)
        .unwrap_or(false)
}

fn app_is_render_creative(app: &AppLiveMetric) -> bool {
    if app.category.as_deref() == Some("creative") {
        return true;
    }
    canonicalize_app_identity(&app.app_key, Some(&app.name), Some(&app.exe_name))
        .map(|c| c.is_render_creative)
        .unwrap_or(false)
}

fn is_active_render_metric(app: &AppLiveMetric) -> bool {
    app_is_render_creative(app) && (app.cpu_pct >= 8.0 || app.gpu_pct >= 8.0 || app.watts >= 12.0)
}

fn is_active_ai_metric(app: &AppLiveMetric) -> bool {
    let low = app.app_key.trim().to_lowercase();
    if is_ai_workload_key(&low) {
        return true;
    }
    if matches!(low.as_str(), "python" | "pythonw") {
        return app.gpu_pct >= 8.0
            || app.cpu_pct >= 12.0
            || app.watts >= 15.0
            || app.ram_mb >= 1500.0;
    }
    false
}

pub fn is_workload_candidate(app_key: &str, category: Option<&str>) -> bool {
    is_ambiguous_job_key(app_key)
        || is_explicit_headless_render_or_ai_key(app_key)
        || category == Some("creative")
        || canonicalize_app_identity(app_key, None, None)
            .is_some_and(|app| app.is_render_creative)
}

fn is_ambiguous_job_key(key: &str) -> bool {
    matches!(key,
        "python" | "pythonw" | "blender" | "davinci-resolve" | "resolve"
        | "premiere" | "adobe premiere pro" | "after-effects" | "afterfx"
        | "cinema4d" | "maya" | "3dsmax" | "obs" | "obs64" | "obs32"
    )
}

pub fn is_sample_keeping_display_awake(
    rule: &KeepAwakeAppRule,
    sample: &AppMediaActivitySample,
    is_game: bool,
) -> Option<&'static str> {
    if !rule.enabled {
        return None;
    }
    if rule.allow_presentation && !is_game && sample.window_visible && sample.is_presentation_window {
        return Some("presentation");
    }
    if rule.allow_audio
        && sample.audio_active
        && !sample.audio_muted
        && sample.audio_peak > AUDIO_PEAK_THRESHOLD
    {
        return Some("media_audio");
    }
    if rule.allow_video
        && sample.window_visible
        && ((sample.gsmtc_playing && sample.gsmtc_is_video)
            || (sample.video_decode_attributed
                && sample.video_decode_pct >= VIDEO_DECODE_THRESHOLD_PCT))
    {
        return Some("media_video");
    }
    None
}

pub fn evaluate_safety_dominance(input: &SafetyDominanceInput<'_>) -> SafetyEvaluation {
    let mut display_blockers: Vec<IdleBlockerItem> = Vec::new();
    let mut system_blockers: Vec<IdleBlockerItem> = Vec::new();
    let mut freeze_blocked_set: HashSet<String> = HashSet::new();

    // 1. Display blockers (ignored when user explicitly pressed "Tắt màn hình ngay")
    if !input.manual_monitor_off_latched {
        if input.keep_awake_window.oneshot_active {
            let lbl = input
                .keep_awake_window
                .oneshot_label
                .as_deref()
                .unwrap_or("Giữ sáng nhanh");
            let until_txt = input
                .keep_awake_window
                .active_until_ms
                .map(format_hh_mm_local)
                .unwrap_or_else(|| "--:--".into());
            display_blockers.push(IdleBlockerItem {
                kind: "oneshot".into(),
                app_key: None,
                label_vi: lbl.into(),
                detail_vi: format!("Giữ sáng nhanh đến {until_txt}"),
            });
        }

        if !input.keep_awake_window.matched_schedule_names.is_empty() {
            let names = input.keep_awake_window.matched_schedule_names.join(", ");
            let until_txt = input
                .keep_awake_window
                .active_until_ms
                .map(format_hh_mm_local)
                .unwrap_or_else(|| "--:--".into());
            display_blockers.push(IdleBlockerItem {
                kind: "schedule".into(),
                app_key: None,
                label_vi: names,
                detail_vi: format!("Trong lịch giữ sáng đến {until_txt}"),
            });
        }

        for sample in input.media_activity {
            let is_game = app_is_game(&sample.app_key, input.apps);
            // Shell presentation mode can corroborate a window we already identified.
            let shell_corroborated = input.presentation_mode_active
                && sample.app_key.eq_ignore_ascii_case(input.foreground_app_key);
            let matched_rule = input.keep_awake_apps.iter().find(|r| {
                r.app_key.trim().eq_ignore_ascii_case(sample.app_key.trim())
            });
            if let Some(rule) = matched_rule {
                if let Some(kind) = is_sample_keeping_display_awake(rule, sample, is_game) {
                    let display_name = if !rule.name.trim().is_empty() {
                        rule.name.trim()
                    } else if !sample.name.trim().is_empty() {
                        sample.name.trim()
                    } else {
                        sample.app_key.trim()
                    };
                    let detail_vi = match kind {
                        "presentation" if shell_corroborated => {
                            format!("{display_name} đang trình chiếu · Windows đã xác nhận chế độ trình chiếu")
                        }
                        "presentation" => format!("{display_name} đang trình chiếu"),
                        "media_audio" => format!("{display_name} đang phát âm thanh"),
                        _ => format!("{display_name} đang phát video"),
                    };
                    display_blockers.push(IdleBlockerItem {
                        kind: kind.into(),
                        app_key: Some(sample.app_key.to_lowercase()),
                        label_vi: display_name.into(),
                        detail_vi,
                    });
                }
            } else if !is_game && sample.window_visible && sample.is_presentation_window {
                // Non-game slideshow window (e.g. PowerPoint screenClass) keeps display awake automatically.
                let display_name = if !sample.name.trim().is_empty() {
                    sample.name.trim()
                } else {
                    sample.app_key.trim()
                };
                display_blockers.push(IdleBlockerItem {
                    kind: "presentation".into(),
                    app_key: Some(sample.app_key.to_lowercase()),
                    label_vi: display_name.into(),
                    detail_vi: format!("{display_name} đang trình chiếu"),
                });
            }
        }

    }

    // 2. System blockers (NEVER block MonitorOff; ALWAYS dominate multi-app Sleep/Shutdown/Freeze)
    let mut workload_block = false;
    let mut saw_render_or_ai_live = false;

    for app in input.apps {
        let key_low = app.app_key.to_lowercase();
        if is_active_ai_metric(app) {
            saw_render_or_ai_live = true;
            workload_block = true;
            freeze_blocked_set.insert(key_low.clone());
            system_blockers.push(IdleBlockerItem {
                kind: "ai_workload".into(),
                app_key: Some(key_low),
                label_vi: app.name.clone(),
                detail_vi: format!("{} đang chạy tác vụ AI", app.name),
            });
        } else if is_active_render_metric(app) {
            saw_render_or_ai_live = true;
            workload_block = true;
            freeze_blocked_set.insert(key_low.clone());
            system_blockers.push(IdleBlockerItem {
                kind: "render_workload".into(),
                app_key: Some(key_low),
                label_vi: app.name.clone(),
                detail_vi: format!("{} đang render / xử lý đồ họa", app.name),
            });
        } else {
            if is_workload_candidate(&key_low, app.category.as_deref()) {
                freeze_blocked_set.insert(key_low.clone());
            }
            if is_explicit_headless_render_or_ai_key(&key_low)
                || (input.block_on_ambiguous_workload && is_ambiguous_job_key(&key_low))
            {
                workload_block = true;
                system_blockers.push(IdleBlockerItem {
                    kind: "ambiguous_workload".into(),
                    app_key: Some(key_low),
                    label_vi: app.name.clone(),
                    detail_vi: format!("Chưa xác nhận {} đã hoàn tất tác vụ Render / AI", app.name),
                });
            }
        }
    }

    if !saw_render_or_ai_live && input.gpu_video_encode_pct >= 10.0 {
        workload_block = true;
        system_blockers.push(IdleBlockerItem {
            kind: "render_workload".into(),
            app_key: None,
            label_vi: "Mã hóa video".into(),
            detail_vi: format!("GPU Video Encode đang ở {:.0}%", input.gpu_video_encode_pct),
        });
    }

    if input.block_on_ambiguous_workload && input.ambiguous_workload_active {
        for k in input.ambiguous_workload_keys {
            freeze_blocked_set.insert(k.to_lowercase());
        }
        workload_block = true;
        let lbl = input
            .ambiguous_workload_label
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("Render / AI");
        system_blockers.push(IdleBlockerItem {
            kind: "ambiguous_workload".into(),
            app_key: input.ambiguous_workload_keys.first().map(|s| s.to_lowercase()),
            label_vi: lbl.into(),
            detail_vi: format!("Đang giữ an toàn 120 giây sau tác vụ {lbl}"),
        });
    }

    let mut unsaved_block = false;
    if input.protect_unsaved_work {
        for app in input.apps {
            let key_low = app.app_key.to_lowercase();
            if is_unsaved_work_app_key(&key_low, input.unsaved_work_app_keys) {
                unsaved_block = true;
                system_blockers.push(IdleBlockerItem {
                    kind: "unsaved_work".into(),
                    app_key: Some(key_low),
                    label_vi: app.name.clone(),
                    detail_vi: format!("{} có thể chứa dữ liệu chưa lưu", app.name),
                });
            }
        }
    }

    let cap_block = input.profile.sleep_enabled
        && input.profile.shutdown_enabled
        && !input.sleep_to_shutdown_capability.supported;
    if cap_block {
        system_blockers.push(IdleBlockerItem {
            kind: "capability".into(),
            app_key: None,
            label_vi: "Giới hạn Ngủ → Tắt máy".into(),
            detail_vi: input.sleep_to_shutdown_capability.reason_vi.clone(),
        });
    }

    let mut freeze_blocked_app_keys: Vec<String> = freeze_blocked_set.into_iter().collect();
    freeze_blocked_app_keys.sort();

    let allow_monitor_off = input.manual_monitor_off_latched || display_blockers.is_empty();
    let allow_sleep = !workload_block;
    let allow_shutdown = !workload_block && !unsaved_block && !cap_block;

    SafetyEvaluation {
        allow_monitor_off,
        allow_sleep,
        allow_shutdown,
        freeze_blocked_app_keys,
        display_blockers,
        system_blockers,
    }
}

pub fn legacy_default_profile(power_auto: &PowerAutomationSettings) -> StageProfileConfig {
    let monitor_off_enabled = power_auto.auto_monitor_off_enabled;
    match power_auto.active_mode.as_str() {
        "freedom" => StageProfileConfig {
            monitor_off_enabled: false,
            monitor_off_min: 15,
            sleep_enabled: false,
            sleep_after_min: 20,
            shutdown_enabled: false,
            shutdown_after_min: 30,
        },
        "eco" => StageProfileConfig {
            monitor_off_enabled,
            monitor_off_min: 5,
            sleep_enabled: false,
            sleep_after_min: 20,
            shutdown_enabled: false,
            shutdown_after_min: 30,
        },
        "ultra" => StageProfileConfig {
            monitor_off_enabled,
            monitor_off_min: 3,
            sleep_enabled: power_auto.auto_sleep_in_ultra,
            sleep_after_min: 17,
            shutdown_enabled: false,
            shutdown_after_min: 30,
        },
        _ => StageProfileConfig {
            monitor_off_enabled,
            monitor_off_min: 15,
            sleep_enabled: false,
            sleep_after_min: 20,
            shutdown_enabled: false,
            shutdown_after_min: 30,
        },
    }
}

fn sanitize_profile_config(cfg: &StageProfileConfig) -> StageProfileConfig {
    StageProfileConfig {
        monitor_off_enabled: cfg.monitor_off_enabled,
        monitor_off_min: clamp_stage_minutes(cfg.monitor_off_min),
        sleep_enabled: cfg.sleep_enabled,
        sleep_after_min: clamp_stage_minutes(cfg.sleep_after_min),
        shutdown_enabled: cfg.shutdown_enabled,
        shutdown_after_min: clamp_stage_minutes(cfg.shutdown_after_min),
    }
}

pub fn resolve_effective_profile(
    power_auto: &PowerAutomationSettings,
    fg_app_key: &str,
    apps: &[AppLiveMetric],
    gpu_video_encode_pct: f64,
) -> ResolvedStageProfile {
    let mut resolved = resolve_saved_profile(power_auto, fg_app_key, apps, gpu_video_encode_pct);
    if cfg!(windows) && power_auto.idle_policy.keep_system_awake_for_orca {
        // Let the Windows idle policy arbitrate work requests, input and the selected plan.
        // The saved profile can be restored simply by turning the Orca option off.
        resolved.config.sleep_enabled = false;
        resolved.config.shutdown_enabled = false;
    }
    resolved
}

fn resolve_saved_profile(
    power_auto: &PowerAutomationSettings,
    fg_app_key: &str,
    apps: &[AppLiveMetric],
    gpu_video_encode_pct: f64,
) -> ResolvedStageProfile {
    let policy = &power_auto.idle_policy;
    let profiles: &IdleProfileSet = &policy.profiles;

    // 1. Enabled per-app overrides: foreground first, then any running app (largest monitor_off_min tie-break)
    if !fg_app_key.trim().is_empty() {
        if let Some(ov) = policy
            .app_overrides
            .iter()
            .find(|o| o.enabled && o.app_key.trim().eq_ignore_ascii_case(fg_app_key.trim()))
        {
            let lbl = if ov.name.trim().is_empty() {
                ov.app_key.clone()
            } else {
                ov.name.clone()
            };
            return ResolvedStageProfile {
                profile_id: "app-override".into(),
                profile_label_vi: format!("Ghi đè: {lbl}"),
                config: sanitize_profile_config(&ov.profile),
            };
        }
    }

    let bg_override: Option<&AppStageOverride> = policy
        .app_overrides
        .iter()
        .filter(|o| {
            o.enabled
                && apps
                    .iter()
                    .any(|a| a.app_key.eq_ignore_ascii_case(o.app_key.trim()))
        })
        .max_by_key(|o| clamp_stage_minutes(o.profile.monitor_off_min));
    if let Some(ov) = bg_override {
        let lbl = if ov.name.trim().is_empty() {
            ov.app_key.clone()
        } else {
            ov.name.clone()
        };
        return ResolvedStageProfile {
            profile_id: "app-override".into(),
            profile_label_vi: format!("Ghi đè: {lbl}"),
            config: sanitize_profile_config(&ov.profile),
        };
    }

    // 2. Workload profile priority: foreground AI > Render > Game, then running active AI > Render > Game
    let fg_metric = apps
        .iter()
        .find(|a| a.is_foreground || (!fg_app_key.is_empty() && a.app_key.eq_ignore_ascii_case(fg_app_key)));
    if policy.use_custom_policy {
        if let Some(fg) = fg_metric {
            if is_active_ai_metric(fg) {
                return ResolvedStageProfile {
                    profile_id: "ai".into(),
                    profile_label_vi: "AI".into(),
                    config: sanitize_profile_config(&profiles.ai),
                };
            }
            if is_active_render_metric(fg) {
                return ResolvedStageProfile {
                    profile_id: "render".into(),
                    profile_label_vi: "Render".into(),
                    config: sanitize_profile_config(&profiles.render),
                };
            }
            if app_is_game(&fg.app_key, apps) {
                return ResolvedStageProfile {
                    profile_id: "game".into(),
                    profile_label_vi: "Game".into(),
                    config: sanitize_profile_config(&profiles.game),
                };
            }
        }

        if apps.iter().any(is_active_ai_metric) {
            return ResolvedStageProfile {
                profile_id: "ai".into(),
                profile_label_vi: "AI".into(),
                config: sanitize_profile_config(&profiles.ai),
            };
        }
        if apps.iter().any(is_active_render_metric) || gpu_video_encode_pct >= 10.0 {
            return ResolvedStageProfile {
                profile_id: "render".into(),
                profile_label_vi: "Render".into(),
                config: sanitize_profile_config(&profiles.render),
            };
        }
        if apps.iter().any(|a| app_is_game(&a.app_key, apps)) {
            return ResolvedStageProfile {
                profile_id: "game".into(),
                profile_label_vi: "Game".into(),
                config: sanitize_profile_config(&profiles.game),
            };
        }

        ResolvedStageProfile {
            profile_id: "default".into(),
            profile_label_vi: "Mặc định".into(),
            config: sanitize_profile_config(&profiles.default),
        }
    } else {
        ResolvedStageProfile {
            profile_id: "default".into(),
            profile_label_vi: "Mặc định".into(),
            config: sanitize_profile_config(&legacy_default_profile(power_auto)),
        }
    }
}

fn default_capability(raw: &RawSensorTick) -> SleepToShutdownCapability {
    raw.sleep_to_shutdown_capability.clone().unwrap_or_default()
}

fn gate_unconfirmed_display(
    safety: &mut SafetyEvaluation,
    capability: &SleepToShutdownCapability,
    requires_confirmation: bool,
    dry_run: bool,
) {
    if !dry_run && capability.code == DISPLAY_OFF_CONFIRMATION_UNAVAILABLE
        && requires_confirmation
    {
        safety.allow_sleep = false;
        safety.allow_shutdown = false;
        safety.system_blockers.insert(0, IdleBlockerItem {
            kind: "capability".into(),
            app_key: None,
            label_vi: "Không xác nhận được màn hình đã tắt".into(),
            detail_vi: capability.reason_vi.clone(),
        });
    }
}

pub struct IdlePolicyEngine {
    stage: IdleStage,
    display_idle_anchor_ms: Option<i64>,
    post_off_stage_anchor_ms: Option<i64>,
    confirmed_off_at_ms: Option<i64>,
    manual_monitor_off_latched: bool,
    cancelled_action_this_episode: Option<String>,
    snooze_offset_ms: i64,
    last_raw_idle_sec: f64,
    last_tick_ms: Option<i64>,
    last_dry_run: Option<bool>,
    last_profile: Option<StageProfileConfig>,
    last_render_ai_active_ms: Option<i64>,
    last_render_ai_label: Option<String>,
    last_render_ai_keys: Vec<String>,
    dry_run_pending_confirm_ticks: u8,
    last_dry_run_event_vi: Option<String>,
    countdown_notified_action: Option<String>,
    sleep_to_shutdown_armed: bool,
    last_keep_awake_required: bool,
    last_observed_media: Vec<AppMediaActivitySample>,
    last_active_game: Option<ActiveGameSample>,
}

impl Default for IdlePolicyEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl IdlePolicyEngine {
    pub fn new() -> Self {
        Self {
            stage: IdleStage::Active,
            display_idle_anchor_ms: None,
            post_off_stage_anchor_ms: None,
            confirmed_off_at_ms: None,
            manual_monitor_off_latched: false,
            cancelled_action_this_episode: None,
            snooze_offset_ms: 0,
            last_raw_idle_sec: 0.0,
            last_tick_ms: None,
            last_dry_run: None,
            last_profile: None,
            last_render_ai_active_ms: None,
            last_render_ai_label: None,
            last_render_ai_keys: Vec::new(),
            dry_run_pending_confirm_ticks: 0,
            last_dry_run_event_vi: None,
            countdown_notified_action: None,
            sleep_to_shutdown_armed: false,
            last_keep_awake_required: false,
            last_observed_media: Vec::new(),
            last_active_game: None,
        }
    }

    fn foreground_game<'a>(
        &self,
        raw: &'a RawSensorTick,
        policy: &IdleAutomationPolicy,
        resolved: &ResolvedStageProfile,
    ) -> Option<&'a AppLiveMetric> {
        // Explicit precedence: manual display-off, confirmed off state, disabled monitor-off,
        // or an explicit override matching the foreground game suppresses game_activity.
        // An unrelated background app override must not suppress an active foreground game.
        if self.manual_monitor_off_latched
            || raw.display_off_confirmed
            || !resolved.config.monitor_off_enabled
            || has_explicit_foreground_override(policy, &raw.foreground_app_key)
        {
            return None;
        }
        raw.apps.iter().find(|app| {
            app.is_foreground
                && app.app_key.eq_ignore_ascii_case(&raw.foreground_app_key)
                && app_is_game(&app.app_key, &raw.apps)
        })
    }

    fn recent_game_activity(
        &self,
        app_key: &str,
        pid: u32,
        creation_filetime: Option<u64>,
        now_ms: i64,
    ) -> bool {
        let Some(ct) = creation_filetime else {
            return false;
        };
        self.last_active_game.as_ref().is_some_and(|active| {
            active.pid == pid
                && active.creation_filetime == ct
                && active.app_key.eq_ignore_ascii_case(app_key)
                && (0..GAME_DISPLAY_GRACE_MS).contains(&now_ms.saturating_sub(active.last_ms))
        })
    }

    fn observe_game_activity(
        &mut self,
        raw: &RawSensorTick,
        policy: &IdleAutomationPolicy,
        resolved: &ResolvedStageProfile,
        now_ms: i64,
    ) {
        let (Some(game), Some(activity), Some(creation_filetime)) = (
            self.foreground_game(raw, policy, resolved),
            raw.foreground_process_activity,
            raw.foreground_process_activity.and_then(|a| a.pid_creation_filetime),
        )
        else {
            self.last_active_game = None;
            return;
        };
        let recent = self.recent_game_activity(&game.app_key, activity.pid, Some(creation_filetime), now_ms);
        let threshold = if recent {
            GAME_DISPLAY_SUSTAIN_PCT
        } else {
            GAME_DISPLAY_ENTRY_PCT
        };
        // Both raw process signals and a known PID creation lifetime are required.
        // Unknown CPU/3D readings can ride out a short loss of telemetry while lifetime
        // matches, but can never start or renew protection.
        if [activity.cpu_pct, activity.gpu_3d_pct].into_iter().all(|pct| {
            pct.is_some_and(|pct| (threshold..=100.0).contains(&pct))
        }) {
            self.last_active_game = Some(ActiveGameSample {
                app_key: game.app_key.clone(),
                pid: activity.pid,
                creation_filetime,
                last_ms: now_ms,
            });
        } else if !recent {
            self.last_active_game = None;
        }
    }

    fn apply_game_display_blocker(
        &self,
        raw: &RawSensorTick,
        policy: &IdleAutomationPolicy,
        resolved: &ResolvedStageProfile,
        now_ms: i64,
        safety: &mut SafetyEvaluation,
    ) {
        let (Some(game), Some(activity)) = (
            self.foreground_game(raw, policy, resolved),
            raw.foreground_process_activity,
        )
        else {
            return;
        };
        if self.recent_game_activity(
            &game.app_key,
            activity.pid,
            activity.pid_creation_filetime,
            now_ms,
        ) {
            safety.allow_monitor_off = false;
            safety.display_blockers.push(IdleBlockerItem {
                kind: "game_activity".into(),
                app_key: Some(game.app_key.clone()),
                label_vi: game.name.clone(),
                detail_vi: format!("{} có hoạt động đồ họa và CPU ở tiền cảnh", game.name),
            });
        }
    }

    pub fn is_manual_monitor_off_latched(&self) -> bool {
        self.manual_monitor_off_latched
    }

    pub fn is_monitor_off_for_idle(&self) -> bool {
        self.confirmed_off_at_ms.is_some() && self.last_dry_run == Some(false)
    }

    pub fn on_manual_monitor_off(&mut self, now_ms: i64) {
        self.last_active_game = None;
        self.manual_monitor_off_latched = true;
        self.last_raw_idle_sec = 0.0;
        self.stage = IdleStage::MonitorOffPendingConfirm;
        self.display_idle_anchor_ms = Some(now_ms);
        self.post_off_stage_anchor_ms = None;
        self.confirmed_off_at_ms = None;
        self.countdown_notified_action = None;
        self.snooze_offset_ms = 0;
        self.dry_run_pending_confirm_ticks = 0;
        self.last_keep_awake_required = false;
    }

    pub fn cancel_countdown(&mut self) -> bool {
        match self.stage {
            IdleStage::CountdownSleep => {
                self.cancelled_action_this_episode = Some("sleep".into());
                self.stage = IdleStage::MonitorOffConfirmed;
                self.countdown_notified_action = None;
                true
            }
            IdleStage::CountdownShutdown => {
                self.cancelled_action_this_episode = Some("shutdown".into());
                self.stage = IdleStage::MonitorOffConfirmed;
                self.countdown_notified_action = None;
                true
            }
            _ => false,
        }
    }

    pub fn snooze_countdown(&mut self, minutes: u32) -> bool {
        let mins = minutes.clamp(1, 120) as i64;
        match self.stage {
            IdleStage::CountdownSleep | IdleStage::CountdownShutdown => {
                self.snooze_offset_ms += mins * 60_000;
                self.stage = IdleStage::MonitorOffConfirmed;
                self.countdown_notified_action = None;
                true
            }
            _ => false,
        }
    }

    fn clear_episode_state(&mut self, now_ms: i64) {
        self.manual_monitor_off_latched = false;
        self.cancelled_action_this_episode = None;
        self.snooze_offset_ms = 0;
        self.confirmed_off_at_ms = None;
        self.post_off_stage_anchor_ms = None;
        self.countdown_notified_action = None;
        self.dry_run_pending_confirm_ticks = 0;
        self.sleep_to_shutdown_armed = false;
        self.display_idle_anchor_ms = Some(now_ms);
    }

    pub fn abort_power_transition(&mut self, now_ms: i64) {
        self.clear_episode_state(now_ms);
        self.stage = IdleStage::CountingToMonitorOff;
    }

    fn system_target(
        &self,
        profile: &StageProfileConfig,
        safety: &SafetyEvaluation,
    ) -> Option<(&'static str, u32, u64, bool)> {
        let (action, minutes, warning, allowed) = if profile.sleep_enabled {
            ("sleep", profile.sleep_after_min, SLEEP_COUNTDOWN_SEC, safety.allow_sleep)
        } else if profile.shutdown_enabled {
            ("shutdown", profile.shutdown_after_min, SHUTDOWN_COUNTDOWN_SEC, safety.allow_shutdown)
        } else {
            return None;
        };
        (self.cancelled_action_this_episode.as_deref() != Some(action))
            .then_some((action, clamp_stage_minutes(minutes), warning, allowed))
    }

    fn update_ambiguous_workload_tracker(
        &mut self,
        raw: &RawSensorTick,
        now_ms: i64,
    ) -> (bool, Option<String>, Vec<String>) {
        let mut live_keys = Vec::new();
        let mut live_label: Option<String> = None;
        for app in &raw.apps {
            if is_active_ai_metric(app) {
                live_keys.push(app.app_key.to_lowercase());
                live_label.get_or_insert_with(|| app.name.clone());
            } else if is_active_render_metric(app) {
                live_keys.push(app.app_key.to_lowercase());
                live_label.get_or_insert_with(|| app.name.clone());
            }
        }
        if !live_keys.is_empty() || raw.gpu_video_encode_pct >= 10.0 {
            self.last_render_ai_active_ms = Some(now_ms);
            self.last_render_ai_label = live_label.or_else(|| Some("Mã hóa video".into()));
            self.last_render_ai_keys = live_keys;
            return (false, self.last_render_ai_label.clone(), self.last_render_ai_keys.clone());
        }
        if let Some(last_ms) = self.last_render_ai_active_ms {
            let elapsed = now_ms - last_ms;
            if elapsed >= 0 && elapsed < AMBIGUOUS_WORKLOAD_HOLD_MS {
                return (
                    true,
                    self.last_render_ai_label.clone(),
                    self.last_render_ai_keys.clone(),
                );
            }
        }
        (false, None, Vec::new())
    }

    fn peek_ambiguous_workload(&self, now_ms: i64) -> (bool, Option<String>, Vec<String>) {
        if let Some(last_ms) = self.last_render_ai_active_ms {
            let elapsed = now_ms - last_ms;
            if elapsed >= 0 && elapsed < AMBIGUOUS_WORKLOAD_HOLD_MS {
                return (
                    true,
                    self.last_render_ai_label.clone(),
                    self.last_render_ai_keys.clone(),
                );
            }
        }
        (false, None, Vec::new())
    }

    fn build_headline(
        stage: IdleStage,
        safety: &SafetyEvaluation,
        keep_awake: &KeepAwakeWindowEval,
        seconds_until_next: Option<u64>,
        next_action: Option<&str>,
        pending_countdown: Option<&PendingPowerCountdown>,
        last_dry_run_event_vi: Option<&str>,
    ) -> String {
        if let Some(cd) = pending_countdown {
            let act_vi = if cd.action == "shutdown" {
                "Tắt máy"
            } else {
                "Ngủ"
            };
            return format!(
                "Chuẩn bị {act_vi} sau {} · Bấm Hủy hoặc Hoãn 15 phút",
                format_mm_ss(cd.remaining_sec)
            );
        }
        match stage {
            IdleStage::CompletedDryRun => last_dry_run_event_vi
                .unwrap_or("Đã hoàn tất chu trình diễn tập (Dry-run)")
                .to_string(),
            IdleStage::KeepingAwake => {
                if keep_awake.oneshot_active {
                    let until_txt = keep_awake
                        .active_until_ms
                        .map(format_hh_mm_local)
                        .unwrap_or_else(|| "--:--".into());
                    let lbl = keep_awake
                        .oneshot_label
                        .as_deref()
                        .unwrap_or("Giữ sáng nhanh");
                    return format!("Đang giữ sáng đến {until_txt} · {lbl}");
                }
                if let Some(first) = safety.display_blockers.first() {
                    return format!("Đang giữ sáng · {}", first.detail_vi);
                }
                "Đang giữ sáng".into()
            }
            IdleStage::CountingToMonitorOff => {
                if let Some(sec) = seconds_until_next {
                    format!("Màn hình sẽ tắt sau {}", format_mm_ss(sec))
                } else {
                    "Đang đếm giờ tắt màn hình".into()
                }
            }
            IdleStage::MonitorOffPendingConfirm => {
                safety.system_blockers.iter()
                    .find(|blocker| blocker.label_vi == "Không xác nhận được màn hình đã tắt")
                    .map(|blocker| blocker.detail_vi.clone())
                    .unwrap_or_else(|| "Đã gửi lệnh tắt màn hình · đang chờ xác nhận".into())
            }
            IdleStage::MonitorOffConfirmed => {
                if let Some(blk) = safety.system_blockers.first() {
                    let act = match next_action {
                        Some("sleep") => "Ngủ",
                        Some("shutdown") => "Tắt máy",
                        _ => "nghỉ nguồn",
                    };
                    format!("Đã hoãn {act} · {}", blk.detail_vi)
                } else if let (Some(act), Some(sec)) = (next_action, seconds_until_next) {
                    let act_vi = if act == "shutdown" {
                        "Tắt máy"
                    } else {
                        "Ngủ"
                    };
                    format!("Sẽ {act_vi} sau {}", format_mm_ss(sec))
                } else {
                    "Đang giữ máy hoạt động".into()
                }
            }
            IdleStage::Sleeping => "Máy đang trong trạng thái Ngủ".into(),
            IdleStage::ShutdownRequested => "Đã gửi yêu cầu tắt máy".into(),
            IdleStage::Active => {
                if let Some(blk) = safety.system_blockers.first() {
                    format!("Đang dùng máy · {}", blk.label_vi)
                } else {
                    "Đang dùng máy".into()
                }
            }
            IdleStage::CountdownSleep | IdleStage::CountdownShutdown => {
                "Đang đếm ngược chuyển trạng thái nguồn".into()
            }
        }
    }

    pub fn tick(
        &mut self,
        raw: &RawSensorTick,
        power_auto: &PowerAutomationSettings,
        now_ms: i64,
    ) -> IdleTickOutput {
        let (wd, sec) = local_weekday_and_sec(now_ms);
        self.tick_at_local_time(raw, power_auto, now_ms, wd, sec)
    }

    pub fn tick_at_local_time(
        &mut self,
        raw: &RawSensorTick,
        power_auto: &PowerAutomationSettings,
        now_ms: i64,
        weekday_iso: u8,
        sec_of_day: u32,
    ) -> IdleTickOutput {
        let policy: &IdleAutomationPolicy = &power_auto.idle_policy;
        let cap = default_capability(raw);
        let mut actions: Vec<IdleAction> = Vec::new();
        let mut logs: Vec<String> = Vec::new();

        self.last_observed_media = raw.media_activity.clone();

        let (amb_active, amb_label, amb_keys) = self.update_ambiguous_workload_tracker(raw, now_ms);
        let resolved = resolve_effective_profile(
            power_auto,
            &raw.foreground_app_key,
            &raw.apps,
            raw.gpu_video_encode_pct,
        );
        let timeline = compute_derived_timeline(&resolved.config, cap.supported);
        let keep_awake = evaluate_keep_awake_union(
            &policy.schedules,
            policy.one_shot_until_ms,
            policy.one_shot_label.as_deref(),
            now_ms,
            weekday_iso,
            sec_of_day,
        );

        let user_interacted = !raw.idle_sec.is_finite()
            || raw.idle_sec < 0.0
            || (raw.idle_sec < 3.0 && !self.manual_monitor_off_latched)
            || raw.idle_sec + 0.25 < self.last_raw_idle_sec;
        let raw_dt_ms = self.last_tick_ms.map(|prev| now_ms - prev).unwrap_or(0);
        let clock_or_wake_jump = self.last_tick_ms.is_some()
            && (raw_dt_ms > WAKE_GAP_MS || raw_dt_ms < CLOCK_BACKWARD_JUMP_MS);

        self.last_tick_ms = Some(now_ms);
        self.last_raw_idle_sec = raw.idle_sec;
        let mode_changed = self.last_dry_run.replace(policy.dry_run)
            .is_some_and(|previous| previous != policy.dry_run);
        let profile_changed = self.last_profile.replace(resolved.config.clone())
            .is_some_and(|previous| previous != resolved.config);

        if mode_changed || profile_changed {
            // Keep a cancellation latched across configuration changes until user input.
            let cancelled = self.cancelled_action_this_episode.take();
            self.abort_power_transition(now_ms);
            self.cancelled_action_this_episode = cancelled;
        }

        // Disabled policy: still compute honest status & release keep-awake request
        if !policy.enabled {
            self.last_active_game = None;
            let safety = evaluate_safety_dominance(&SafetyDominanceInput {
                profile: &resolved.config,
                keep_awake_window: &keep_awake,
                keep_awake_apps: &policy.keep_awake_apps,
                media_activity: &raw.media_activity,
                presentation_mode_active: raw.presentation_mode_active,
                foreground_app_key: &raw.foreground_app_key,
                apps: &raw.apps,
                gpu_video_encode_pct: raw.gpu_video_encode_pct,
                protect_unsaved_work: policy.protect_unsaved_work,
                block_on_ambiguous_workload: policy.block_on_ambiguous_workload,
                unsaved_work_app_keys: &policy.unsaved_work_app_keys,
                ambiguous_workload_active: amb_active,
                ambiguous_workload_label: amb_label.as_deref(),
                ambiguous_workload_keys: &amb_keys,
                manual_monitor_off_latched: false,
                sleep_to_shutdown_capability: &cap,
            });
            self.clear_episode_state(now_ms);
            self.stage = IdleStage::Active;
            self.last_keep_awake_required = false;
            return IdleTickOutput {
                status: IdleAutomationLiveStatus {
                    active_profile_id: resolved.profile_id,
                    active_profile_label: resolved.profile_label_vi,
                    stage: IdleStage::Active.as_str().into(),
                    effective_display_idle_sec: 0.0,
                    next_action: None,
                    seconds_until_next_action: None,
                    derived_timeline: timeline,
                    display_blockers: safety.display_blockers,
                    system_blockers: safety.system_blockers,
                    pending_countdown: None,
                    sleep_to_shutdown_capability: cap,
                    status_headline_vi: "Tự động nghỉ màn hình / nguồn đang tắt".into(),
                    observed_media_apps: raw.media_activity.clone(),
                    dry_run_active: policy.dry_run,
                    system_keep_awake_active: false,
                    orca_power_status: None,
                    last_dry_run_event_vi: self.last_dry_run_event_vi.clone(),
                },
                actions,
                keep_awake_required: false,
                is_monitor_off_for_idle: false,
                freeze_blocked_app_keys: safety.freeze_blocked_app_keys,
                log_messages: logs,
            };
        }

        // User input cancels active countdowns, clears manual monitor-off latch, and resets episode
        if user_interacted {
            let had_countdown = matches!(
                self.stage,
                IdleStage::CountdownSleep | IdleStage::CountdownShutdown
            );
            self.clear_episode_state(now_ms);
            if had_countdown {
                logs.push("Phát hiện thao tác người dùng — đã hủy đếm ngược nghỉ nguồn".into());
            }
            self.stage = IdleStage::Active;
        }

        if !policy.dry_run && self.confirmed_off_at_ms.is_some() && !raw.display_off_confirmed {
            // A monitor can wake without local input. Drop the authorization for
            // downstream power stages as soon as the observed display state changes.
            let cancelled = self.cancelled_action_this_episode.take();
            self.abort_power_transition(now_ms);
            self.cancelled_action_this_episode = cancelled;
        }

        let mut safety = evaluate_safety_dominance(&SafetyDominanceInput {
            profile: &resolved.config,
            keep_awake_window: &keep_awake,
            keep_awake_apps: &policy.keep_awake_apps,
            media_activity: &raw.media_activity,
            presentation_mode_active: raw.presentation_mode_active,
            foreground_app_key: &raw.foreground_app_key,
            apps: &raw.apps,
            gpu_video_encode_pct: raw.gpu_video_encode_pct,
            protect_unsaved_work: policy.protect_unsaved_work,
            block_on_ambiguous_workload: policy.block_on_ambiguous_workload,
            unsaved_work_app_keys: &policy.unsaved_work_app_keys,
            ambiguous_workload_active: amb_active,
            ambiguous_workload_label: amb_label.as_deref(),
            ambiguous_workload_keys: &amb_keys,
            manual_monitor_off_latched: self.manual_monitor_off_latched,
            sleep_to_shutdown_capability: &cap,
        });
        self.observe_game_activity(raw, policy, &resolved, now_ms);
        self.apply_game_display_blocker(raw, policy, &resolved, now_ms, &mut safety);
        gate_unconfirmed_display(&mut safety, &cap,
            resolved.config.monitor_off_enabled || self.manual_monitor_off_latched, policy.dry_run);

        // Clock drift / wake resume safety guard (AC-14): NEVER fire blind sleep/shutdown!
        let mut reset_from_clock_jump = false;
        if clock_or_wake_jump && !user_interacted {
            if self.stage == IdleStage::Sleeping
                && self.sleep_to_shutdown_armed
                && cap.supported
                && resolved.config.shutdown_enabled
                && safety.allow_shutdown
                && safety.allow_monitor_off
                && self.cancelled_action_this_episode.as_deref() != Some("shutdown")
            {
                self.sleep_to_shutdown_armed = false;
                self.confirmed_off_at_ms = Some(now_ms);
                self.post_off_stage_anchor_ms = Some(
                    now_ms
                        - clamp_stage_minutes(resolved.config.shutdown_after_min) as i64 * 60_000,
                );
                self.stage = IdleStage::CountdownShutdown;
                self.countdown_notified_action = Some("shutdown".into());
                let headline = format!(
                    "Vừa đánh thức từ Ngủ — sẽ Tắt máy sau {} nếu không hủy",
                    format_mm_ss(SHUTDOWN_COUNTDOWN_SEC)
                );
                actions.push(IdleAction::NotifyCountdown {
                    action: "shutdown".into(),
                    remaining_sec: SHUTDOWN_COUNTDOWN_SEC,
                    headline: headline.clone(),
                });
                logs.push(headline);
            } else {
                // Re-anchor safely without firing immediately
                reset_from_clock_jump = true;
                self.confirmed_off_at_ms = None;
                self.post_off_stage_anchor_ms = None;
                self.countdown_notified_action = None;
                self.snooze_offset_ms = 0;
                self.sleep_to_shutdown_armed = false;
                self.display_idle_anchor_ms = Some(now_ms);
                if matches!(
                    self.stage,
                    IdleStage::MonitorOffConfirmed
                        | IdleStage::CountdownSleep
                        | IdleStage::Sleeping
                        | IdleStage::CountdownShutdown
                ) {
                    self.stage = IdleStage::Active;
                    logs.push(
                        "Phát hiện tỉnh giấc hoặc lệch đồng hồ hệ thống — đã đặt lại bộ đếm an toàn"
                            .into(),
                    );
                }
            }
        }

        let mut keep_awake_required = false;
        let mut effective_display_idle_sec = 0.0_f64;
        let mut next_action: Option<String> = None;
        let mut seconds_until_next: Option<u64> = None;
        let mut pending_countdown: Option<PendingPowerCountdown> = None;

        let t_mon_sec = clamp_stage_minutes(resolved.config.monitor_off_min) as f64 * 60.0;
        let t_mon_enabled = resolved.config.monitor_off_enabled;

        let target_stage2 = self.system_target(&resolved.config, &safety);

        // Main FSM transitions
        if matches!(self.stage, IdleStage::CompletedDryRun | IdleStage::ShutdownRequested) {
            // Stay until user interacts
            keep_awake_required = false;
        } else if self.stage == IdleStage::Sleeping {
            keep_awake_required = false;
            next_action = if self.sleep_to_shutdown_armed {
                Some("shutdown".into())
            } else {
                None
            };
        } else if !self.manual_monitor_off_latched && !safety.display_blockers.is_empty() {
            // Display blocker active -> hold awake and continuously RESET idle anchor to now_ms
            self.stage = IdleStage::KeepingAwake;
            self.display_idle_anchor_ms = Some(now_ms);
            self.post_off_stage_anchor_ms = None;
            self.confirmed_off_at_ms = None;
            self.countdown_notified_action = None;
                self.snooze_offset_ms = 0;
            effective_display_idle_sec = 0.0;
            keep_awake_required = true;
        } else {
            match self.stage {
                IdleStage::KeepingAwake => {
                    // Instant all DisplayBlockers cleared: RESET full countdown from 0 (never resume paused!)
                    self.display_idle_anchor_ms = Some(now_ms);
                    effective_display_idle_sec = 0.0;
                    if t_mon_enabled {
                        self.stage = IdleStage::CountingToMonitorOff;
                        next_action = Some("monitor_off".into());
                        seconds_until_next = Some(t_mon_sec.ceil() as u64);
                    } else if target_stage2.is_some() {
                        self.post_off_stage_anchor_ms = Some(now_ms);
                        self.stage = IdleStage::MonitorOffConfirmed;
                    } else {
                        self.stage = IdleStage::Active;
                    }
                }
                IdleStage::Active => {
                    if t_mon_enabled {
                        let initial_anchor = if user_interacted || reset_from_clock_jump {
                            now_ms
                        } else {
                            now_ms - (raw.idle_sec.max(0.0) * 1000.0) as i64
                        };
                        self.display_idle_anchor_ms = Some(initial_anchor);
                        self.stage = IdleStage::CountingToMonitorOff;
                        effective_display_idle_sec =
                            ((now_ms - initial_anchor).max(0) as f64) / 1000.0;
                        let rem = (t_mon_sec - effective_display_idle_sec).max(0.0);
                        next_action = Some("monitor_off".into());
                        seconds_until_next = Some(rem.ceil() as u64);
                        if effective_display_idle_sec >= t_mon_sec {
                            if policy.dry_run {
                                self.last_dry_run_event_vi = Some(format!(
                                    "Diễn tập (Dry-run): sẽ tắt màn hình sau {} phút",
                                    clamp_stage_minutes(resolved.config.monitor_off_min)
                                ));
                                logs.push(self.last_dry_run_event_vi.clone().unwrap());
                            } else {
                                actions.push(IdleAction::TriggerMonitorOff);
                                logs.push(format!(
                                    "Không thao tác đủ {} phút — gửi lệnh tắt màn hình",
                                    clamp_stage_minutes(resolved.config.monitor_off_min)
                                ));
                            }
                            self.stage = IdleStage::MonitorOffPendingConfirm;
                            self.dry_run_pending_confirm_ticks = 0;
                        }
                    } else if target_stage2.is_some() {
                        // Skip display-off stage entirely when monitor_off_enabled == false
                        let initial_anchor = if user_interacted || reset_from_clock_jump {
                            now_ms
                        } else {
                            now_ms - (raw.idle_sec.max(0.0) * 1000.0) as i64
                        };
                        self.post_off_stage_anchor_ms = Some(initial_anchor);
                        self.stage = IdleStage::MonitorOffConfirmed;
                    }
                }
                IdleStage::CountingToMonitorOff => {
                    if !t_mon_enabled {
                        if target_stage2.is_some() {
                            self.post_off_stage_anchor_ms = Some(now_ms);
                            self.stage = IdleStage::MonitorOffConfirmed;
                        } else {
                            self.stage = IdleStage::Active;
                        }
                    } else {
                        let anchor = *self.display_idle_anchor_ms.get_or_insert(now_ms);
                        effective_display_idle_sec = ((now_ms - anchor).max(0) as f64) / 1000.0;
                        let rem = (t_mon_sec - effective_display_idle_sec).max(0.0);
                        next_action = Some("monitor_off".into());
                        seconds_until_next = Some(rem.ceil() as u64);
                        if effective_display_idle_sec >= t_mon_sec {
                            if policy.dry_run {
                                self.last_dry_run_event_vi = Some(format!(
                                    "Diễn tập (Dry-run): sẽ tắt màn hình sau {} phút",
                                    clamp_stage_minutes(resolved.config.monitor_off_min)
                                ));
                                logs.push(self.last_dry_run_event_vi.clone().unwrap());
                            } else {
                                actions.push(IdleAction::TriggerMonitorOff);
                                logs.push(format!(
                                    "Không thao tác đủ {} phút — gửi lệnh tắt màn hình",
                                    clamp_stage_minutes(resolved.config.monitor_off_min)
                                ));
                            }
                            self.stage = IdleStage::MonitorOffPendingConfirm;
                            self.dry_run_pending_confirm_ticks = 0;
                        }
                    }
                }
                IdleStage::MonitorOffPendingConfirm => {
                    let confirmed = if policy.dry_run {
                        self.dry_run_pending_confirm_ticks =
                            self.dry_run_pending_confirm_ticks.saturating_add(1);
                        self.dry_run_pending_confirm_ticks >= 1
                    } else {
                        raw.display_off_confirmed && cap.code != DISPLAY_OFF_CONFIRMATION_UNAVAILABLE
                    };

                    if confirmed {
                        self.confirmed_off_at_ms = Some(now_ms);
                        self.post_off_stage_anchor_ms = Some(now_ms);
                        self.stage = IdleStage::MonitorOffConfirmed;
                        if let Some((act, wait_min, _, _)) = target_stage2 {
                            next_action = Some(act.into());
                            seconds_until_next = Some(wait_min as u64 * 60);
                        }
                    } else if cap.code != DISPLAY_OFF_CONFIRMATION_UNAVAILABLE {
                        if let Some((act, _, _, _)) = target_stage2 {
                            next_action = Some(act.into());
                        }
                    }
                }
                IdleStage::MonitorOffConfirmed => {
                    if let Some((act, wait_min, cd_sec, allowed)) = target_stage2 {
                        next_action = Some(act.into());
                        if !allowed {
                            // O2 / AC-10 / AC-11: reset post-off stage timer while SystemBlocker is active
                            self.post_off_stage_anchor_ms = Some(now_ms);
                            self.snooze_offset_ms = 0;
                            seconds_until_next = Some(wait_min as u64 * 60);
                        } else {
                            let anchor = *self.post_off_stage_anchor_ms.get_or_insert(now_ms);
                            let wait_ms = (wait_min as i64 * 60_000).max(cd_sec as i64 * 1000);
                            let deadline_ms = anchor + wait_ms + self.snooze_offset_ms;
                            let rem_ms = (deadline_ms - now_ms).max(0);
                            let rem_sec = ((rem_ms + 999) / 1000) as u64;
                            seconds_until_next = Some(rem_sec);

                            if rem_sec <= cd_sec {
                                // A late poll must still give the full warning window.
                                self.snooze_offset_ms +=
                                    (now_ms + cd_sec as i64 * 1000 - deadline_ms).max(0);
                                seconds_until_next = Some(cd_sec);
                                self.stage = if act == "shutdown" {
                                    IdleStage::CountdownShutdown
                                } else {
                                    IdleStage::CountdownSleep
                                };
                                let cd_rem = cd_sec;
                                pending_countdown = Some(PendingPowerCountdown {
                                    action: act.into(),
                                    remaining_sec: cd_rem,
                                    total_sec: cd_sec,
                                    can_cancel: true,
                                    can_snooze: true,
                                    command_preview: if act == "shutdown" {
                                        NONFORCED_SHUTDOWN_COMMAND_PREVIEW.into()
                                    } else {
                                        "SetSuspendState (Sleep)".into()
                                    },
                                });
                                if self.countdown_notified_action.as_deref() != Some(act) {
                                    self.countdown_notified_action = Some(act.into());
                                    let headline = format!(
                                        "Chuẩn bị {} sau {}",
                                        if act == "shutdown" { "Tắt máy" } else { "Ngủ" },
                                        format_mm_ss(cd_rem)
                                    );
                                    actions.push(IdleAction::NotifyCountdown {
                                        action: act.into(),
                                        remaining_sec: cd_rem,
                                        headline: headline.clone(),
                                    });
                                    logs.push(headline);
                                }
                            }
                        }
                    } else {
                        next_action = None;
                        seconds_until_next = None;
                    }
                }
                IdleStage::CountdownSleep | IdleStage::CountdownShutdown => {
                    let expected_act = if self.stage == IdleStage::CountdownShutdown {
                        "shutdown"
                    } else {
                        "sleep"
                    };
                    match target_stage2 {
                        Some((act, wait_min, cd_sec, allowed)) if act == expected_act && allowed => {
                            let anchor = *self.post_off_stage_anchor_ms.get_or_insert(now_ms);
                            let wait_ms = (wait_min as i64 * 60_000).max(cd_sec as i64 * 1000);
                            let deadline_ms = anchor + wait_ms + self.snooze_offset_ms;
                            let rem_ms = (deadline_ms - now_ms).max(0);
                            let rem_sec = ((rem_ms + 999) / 1000) as u64;
                            next_action = Some(act.into());
                            seconds_until_next = Some(rem_sec);

                            if rem_ms <= 0 {
                                self.countdown_notified_action = None;
                                if policy.dry_run {
                                    let msg = if act == "shutdown" {
                                        format!(
                                            "Diễn tập (Dry-run): sẽ chạy {NONFORCED_SHUTDOWN_COMMAND_PREVIEW}"
                                        )
                                    } else {
                                        "Diễn tập (Dry-run): sẽ chuyển máy sang chế độ Ngủ (Sleep)"
                                            .into()
                                    };
                                    self.last_dry_run_event_vi = Some(msg.clone());
                                    self.stage = IdleStage::CompletedDryRun;
                                    logs.push(msg);
                                } else if act == "shutdown" {
                                    actions.push(IdleAction::TriggerShutdownNonForced);
                                    self.stage = IdleStage::ShutdownRequested;
                                    logs.push(format!(
                                        "Hết đếm ngược an toàn — gọi {NONFORCED_SHUTDOWN_COMMAND_PREVIEW}"
                                    ));
                                } else {
                                    self.sleep_to_shutdown_armed =
                                        resolved.config.shutdown_enabled && cap.supported;
                                    actions.push(IdleAction::TriggerSleep);
                                    self.stage = IdleStage::Sleeping;
                                    logs.push(
                                        "Hết đếm ngược an toàn — chuyển máy sang chế độ Ngủ".into(),
                                    );
                                }
                            } else {
                                pending_countdown = Some(PendingPowerCountdown {
                                    action: act.into(),
                                    remaining_sec: rem_sec,
                                    total_sec: cd_sec,
                                    can_cancel: true,
                                    can_snooze: true,
                                    command_preview: if act == "shutdown" {
                                        NONFORCED_SHUTDOWN_COMMAND_PREVIEW.into()
                                    } else {
                                        "SetSuspendState (Sleep)".into()
                                    },
                                });
                            }
                        }
                        _ => {
                            // Blocker appeared or config changed during countdown -> abort & reset
                            self.stage = IdleStage::MonitorOffConfirmed;
                            self.post_off_stage_anchor_ms = Some(now_ms);
                            self.countdown_notified_action = None;
                            self.snooze_offset_ms = 0;
                            logs.push("Đã dừng đếm ngược nguồn do điều kiện an toàn thay đổi".into());
                        }
                    }
                }
                IdleStage::Sleeping | IdleStage::CompletedDryRun | IdleStage::ShutdownRequested => {}
            }
        }

        // Edge-case: if we just entered CountdownSleep/CountdownShutdown from MonitorOffConfirmed on the exact
        // tick where rem_ms == 0, don't execute immediately — keep 1 tick for safe warning.
        self.last_keep_awake_required = keep_awake_required;

        let headline = Self::build_headline(
            self.stage,
            &safety,
            &keep_awake,
            seconds_until_next,
            next_action.as_deref(),
            pending_countdown.as_ref(),
            self.last_dry_run_event_vi.as_deref(),
        );

        let is_monitor_off_for_idle = self.is_monitor_off_for_idle();

        IdleTickOutput {
            status: IdleAutomationLiveStatus {
                active_profile_id: resolved.profile_id,
                active_profile_label: resolved.profile_label_vi,
                stage: self.stage.as_str().into(),
                effective_display_idle_sec: (effective_display_idle_sec * 10.0).round() / 10.0,
                next_action,
                seconds_until_next_action: seconds_until_next,
                derived_timeline: timeline,
                display_blockers: safety.display_blockers,
                system_blockers: safety.system_blockers,
                pending_countdown,
                sleep_to_shutdown_capability: cap,
                status_headline_vi: headline,
                observed_media_apps: raw.media_activity.clone(),
                dry_run_active: policy.dry_run,
                system_keep_awake_active: false,
                orca_power_status: None,
                last_dry_run_event_vi: self.last_dry_run_event_vi.clone(),
            },
            actions,
            keep_awake_required,
            is_monitor_off_for_idle,
            freeze_blocked_app_keys: safety.freeze_blocked_app_keys,
            log_messages: logs,
        }
    }

    /// Pure non-mutating diagnostic preview for `run_idle_rule_diagnostic` (O3).
    pub fn diagnostic_snapshot(
        &self,
        raw: &RawSensorTick,
        power_auto: &PowerAutomationSettings,
        now_ms: i64,
    ) -> IdleAutomationLiveStatus {
        let (wd, sec) = local_weekday_and_sec(now_ms);
        let policy = &power_auto.idle_policy;
        let cap = default_capability(raw);
        let (amb_active, amb_label, amb_keys) = self.peek_ambiguous_workload(now_ms);
        let resolved = resolve_effective_profile(
            power_auto,
            &raw.foreground_app_key,
            &raw.apps,
            raw.gpu_video_encode_pct,
        );
        let timeline = compute_derived_timeline(&resolved.config, cap.supported);
        let keep_awake = evaluate_keep_awake_union(
            &policy.schedules,
            policy.one_shot_until_ms,
            policy.one_shot_label.as_deref(),
            now_ms,
            wd,
            sec,
        );
        let mut safety = evaluate_safety_dominance(&SafetyDominanceInput {
            profile: &resolved.config,
            keep_awake_window: &keep_awake,
            keep_awake_apps: &policy.keep_awake_apps,
            media_activity: &raw.media_activity,
            presentation_mode_active: raw.presentation_mode_active,
            foreground_app_key: &raw.foreground_app_key,
            apps: &raw.apps,
            gpu_video_encode_pct: raw.gpu_video_encode_pct,
            protect_unsaved_work: policy.protect_unsaved_work,
            block_on_ambiguous_workload: policy.block_on_ambiguous_workload,
            unsaved_work_app_keys: &policy.unsaved_work_app_keys,
            ambiguous_workload_active: amb_active,
            ambiguous_workload_label: amb_label.as_deref(),
            ambiguous_workload_keys: &amb_keys,
            manual_monitor_off_latched: self.manual_monitor_off_latched,
            sleep_to_shutdown_capability: &cap,
        });
        if policy.enabled {
            self.apply_game_display_blocker(raw, policy, &resolved, now_ms, &mut safety);
        }
        gate_unconfirmed_display(&mut safety, &cap,
            resolved.config.monitor_off_enabled || self.manual_monitor_off_latched, policy.dry_run);
        let stage = if !policy.enabled {
            IdleStage::Active
        } else if !safety.allow_monitor_off && !matches!(self.stage,
            IdleStage::Sleeping | IdleStage::CompletedDryRun | IdleStage::ShutdownRequested
        ) {
            IdleStage::KeepingAwake
        } else if self.stage == IdleStage::KeepingAwake && safety.allow_monitor_off {
            IdleStage::Active
        } else {
            self.stage
        };
        let mut next_action = None;
        let mut seconds_until_next_action = None;
        let mut pending_countdown = None;
        if matches!(stage, IdleStage::MonitorOffConfirmed | IdleStage::CountdownSleep | IdleStage::CountdownShutdown) {
            if let Some((action, minutes, warning, true)) = self.system_target(&resolved.config, &safety) {
                if let Some(anchor) = self.post_off_stage_anchor_ms {
                    let wait_ms = (i64::from(minutes) * 60_000).max(warning as i64 * 1000);
                    let remaining_ms = (anchor + wait_ms + self.snooze_offset_ms - now_ms).max(0);
                    let remaining_sec = (remaining_ms as u64).div_ceil(1000);
                    next_action = Some(action.to_string());
                    seconds_until_next_action = Some(remaining_sec);
                    if matches!((stage, action), (IdleStage::CountdownSleep, "sleep") | (IdleStage::CountdownShutdown, "shutdown")) {
                        pending_countdown = Some(PendingPowerCountdown {
                            action: action.into(), remaining_sec, total_sec: warning,
                            can_cancel: true, can_snooze: true,
                            command_preview: if action == "shutdown" {
                                NONFORCED_SHUTDOWN_COMMAND_PREVIEW.into()
                            } else {
                                "SetSuspendState (Sleep)".into()
                            },
                        });
                    }
                }
            }
        }
        let headline = Self::build_headline(
            stage,
            &safety,
            &keep_awake,
            seconds_until_next_action,
            next_action.as_deref(),
            pending_countdown.as_ref(),
            self.last_dry_run_event_vi.as_deref(),
        );
        IdleAutomationLiveStatus {
            active_profile_id: resolved.profile_id,
            active_profile_label: resolved.profile_label_vi,
            stage: stage.as_str().into(),
            effective_display_idle_sec: 0.0,
            next_action,
            seconds_until_next_action,
            derived_timeline: timeline,
            display_blockers: safety.display_blockers,
            system_blockers: safety.system_blockers,
            pending_countdown,
            sleep_to_shutdown_capability: cap,
            status_headline_vi: headline,
            observed_media_apps: if raw.media_activity.is_empty() {
                self.last_observed_media.clone()
            } else {
                raw.media_activity.clone()
            },
            dry_run_active: policy.dry_run,
            system_keep_awake_active: false,
            orca_power_status: None,
            last_dry_run_event_vi: self.last_dry_run_event_vi.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ForegroundProcessActivity;

    fn hsr_tick() -> RawSensorTick {
        RawSensorTick {
            foreground_app_key: "honkai-star-rail".into(),
            foreground_process_activity: Some(ForegroundProcessActivity {
                pid: 3808,
                pid_creation_filetime: Some(123_456),
                cpu_pct: Some(6.2),
                gpu_3d_pct: Some(5.14),
            }),
            apps: vec![AppLiveMetric {
                app_key: "honkai-star-rail".into(),
                name: "Honkai: Star Rail".into(),
                exe_name: "StarRail.exe".into(),
                is_foreground: true,
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    fn tick_game(
        engine: &mut IdlePolicyEngine,
        policy: &PowerAutomationSettings,
        raw: &mut RawSensorTick,
        second: u32,
    ) -> IdleTickOutput {
        raw.ts = i64::from(second) * 1_000;
        raw.idle_sec = f64::from(second);
        engine.tick_at_local_time(raw, policy, raw.ts, 1, second)
    }

    fn eco_settings() -> PowerAutomationSettings {
        PowerAutomationSettings { active_mode: "eco".into(), ..Default::default() }
    }

    #[test]
    fn legacy_eco_keeps_hsr_display_on_past_five_minutes_with_attributed_activity() {
        let policy = eco_settings();
        let mut raw = hsr_tick();
        let mut engine = IdlePolicyEngine::new();
        for second in (0..=360).step_by(2) {
            let activity = raw.foreground_process_activity.as_mut().unwrap();
            // Allow brief drops and sustain at lower levels between stronger samples.
            (activity.cpu_pct, activity.gpu_3d_pct) = match second % 6 {
                2 => (None, None),
                4 => (Some(2.0), Some(2.0)),
                _ => (Some(6.2), Some(5.14)),
            };
            let out = tick_game(&mut engine, &policy, &mut raw, second);
            assert!(out.actions.is_empty());
            assert!(out.keep_awake_required);
            assert_eq!(out.status.display_blockers[0].kind, "game_activity");
            assert!(out.status.system_blockers.is_empty());
            assert_eq!(out.status.active_profile_id, "default");
        }
    }

    #[test]
    fn idle_or_unattributed_game_activity_allows_legacy_eco_display_timeout() {
        for (cpu_pct, gpu_3d_pct, foreground) in [
            (Some(0.4), Some(0.8), true),
            (Some(0.4), Some(5.14), true), // A static window may still render.
            (Some(6.2), None, true),
            (None, Some(5.14), true),
            (Some(6.2), Some(5.14), false),
        ] {
            let mut raw = hsr_tick();
            let activity = raw.foreground_process_activity.as_mut().unwrap();
            (activity.cpu_pct, activity.gpu_3d_pct) = (cpu_pct, gpu_3d_pct);
            raw.apps[0].is_foreground = foreground;
            if !foreground {
                raw.foreground_app_key = "desktop".into();
                raw.gpu_video_encode_pct = 25.0;
            }
            raw.gpu_util_pct = 99.0;
            raw.apps[0].gpu_pct = 99.0;
            let out = tick_game(&mut IdlePolicyEngine::new(), &eco_settings(), &mut raw, 300);
            assert_eq!(out.actions, vec![IdleAction::TriggerMonitorOff]);
            assert!(out.status.display_blockers.is_empty());
            if !foreground {
                assert_eq!(out.status.system_blockers[0].kind, "render_workload");
            }
        }
    }

    #[test]
    fn game_pause_resume_and_minimize_each_leave_a_full_custom_timeout() {
        let mut policy = eco_settings();
        policy.idle_policy.use_custom_policy = true;
        policy.idle_policy.profiles.game.monitor_off_min = 10;
        policy.idle_policy.profiles.game.monitor_off_enabled = true;
        let mut raw = hsr_tick();
        let mut engine = IdlePolicyEngine::new();
        assert!(tick_game(&mut engine, &policy, &mut raw, 400).keep_awake_required);

        // A paused game with low activity and a game with unavailable counters
        // both release the blocker after the last positive sample ages out.
        let activity = raw.foreground_process_activity.as_mut().unwrap();
        activity.cpu_pct = Some(0.2);
        activity.gpu_3d_pct = Some(0.5);
        assert!(tick_game(&mut engine, &policy, &mut raw, 405).keep_awake_required);
        raw.foreground_process_activity.as_mut().unwrap().gpu_3d_pct = None;
        let paused = tick_game(&mut engine, &policy, &mut raw, 412);
        assert!(!paused.keep_awake_required);
        assert_eq!(paused.status.seconds_until_next_action, Some(600));

        raw = hsr_tick();
        assert!(tick_game(&mut engine, &policy, &mut raw, 422).keep_awake_required);
        raw.foreground_process_activity = None;
        raw.apps[0].is_foreground = false;
        raw.foreground_app_key.clear();
        let minimized = tick_game(&mut engine, &policy, &mut raw, 424);
        assert!(!minimized.keep_awake_required);
        assert_eq!(minimized.status.seconds_until_next_action, Some(600));
        for second in (434..1024).step_by(10) {
            assert!(tick_game(&mut engine, &policy, &mut raw, second).actions.is_empty());
        }
        assert_eq!(
            tick_game(&mut engine, &policy, &mut raw, 1024).actions,
            vec![IdleAction::TriggerMonitorOff]
        );
    }

    #[test]
    fn game_display_protection_yields_to_manual_off_and_explicit_app_timer() {
        let mut policy = eco_settings();
        let mut raw = hsr_tick();
        let mut engine = IdlePolicyEngine::new();
        assert!(tick_game(&mut engine, &policy, &mut raw, 300).keep_awake_required);
        engine.on_manual_monitor_off(300_500);
        raw.display_off_confirmed = true;
        let manual = tick_game(&mut engine, &policy, &mut raw, 302);
        assert!(!manual.keep_awake_required);
        assert!(manual.status.display_blockers.is_empty());
        assert!(engine.is_manual_monitor_off_latched());

        policy.idle_policy.app_overrides.push(AppStageOverride {
            app_key: raw.foreground_app_key.clone(),
            profile: StageProfileConfig {
                monitor_off_enabled: true,
                monitor_off_min: 7,
                ..Default::default()
            },
            ..Default::default()
        });
        raw.display_off_confirmed = false;
        let override_out = tick_game(&mut IdlePolicyEngine::new(), &policy, &mut raw, 420);
        assert_eq!(override_out.actions, vec![IdleAction::TriggerMonitorOff]);
        assert_eq!(override_out.status.active_profile_id, "app-override");
        assert!(override_out.status.display_blockers.is_empty());

        policy.idle_policy.app_overrides.clear();
        policy.auto_monitor_off_enabled = false;
        let disabled = tick_game(&mut IdlePolicyEngine::new(), &policy, &mut raw, 420);
        assert!(disabled.actions.is_empty());
        assert!(!disabled.keep_awake_required);
    }

    #[test]
    fn paired_cold_vs_warm_two_percent_documents_hysteresis_ambiguity() {
        // Documents current behavior without blindly retuning thresholds or capping gameplay:
        // animated menus cannot be reliably distinguished from active gameplay via CPU+3D alone.
        let policy = eco_settings();

        // (a) Cold constant 2.0% CPU / 2.0% 3D fails 3.0% entry and times out 300s after
        // the last user_interacted tick (idle_sec < 3.0 at t=2s -> TriggerMonitorOff at t=302s).
        let mut cold_raw = hsr_tick();
        let mut cold_engine = IdlePolicyEngine::new();
        let mut cold_triggered = false;
        for second in (0..=302).step_by(2) {
            let activity = cold_raw.foreground_process_activity.as_mut().unwrap();
            activity.cpu_pct = Some(2.0);
            activity.gpu_3d_pct = Some(2.0);
            let out = tick_game(&mut cold_engine, &policy, &mut cold_raw, second);
            assert!(out.status.display_blockers.is_empty());
            assert!(!out.keep_awake_required);
            if out.actions.contains(&IdleAction::TriggerMonitorOff) {
                cold_triggered = true;
            }
        }
        assert!(cold_triggered);

        // (b) Same PID, creation lifetime, and foreground warm after battle (6.2% / 5.14%)
        // drops to constant 2.0% / 2.0%, which satisfies 1.5% sustain and stays awake.
        let mut warm_raw = hsr_tick();
        let mut warm_engine = IdlePolicyEngine::new();
        for second in (0..=360).step_by(2) {
            let activity = warm_raw.foreground_process_activity.as_mut().unwrap();
            if second <= 10 {
                activity.cpu_pct = Some(6.2);
                activity.gpu_3d_pct = Some(5.14);
            } else {
                activity.cpu_pct = Some(2.0);
                activity.gpu_3d_pct = Some(2.0);
            }
            let out = tick_game(&mut warm_engine, &policy, &mut warm_raw, second);
            assert!(out.actions.is_empty());
            assert!(out.keep_awake_required);
            assert_eq!(out.status.display_blockers[0].kind, "game_activity");
        }
    }

    #[test]
    fn unrelated_background_override_does_not_suppress_foreground_game_activity() {
        let mut policy = eco_settings();
        policy.idle_policy.app_overrides.push(AppStageOverride {
            app_key: "discord".into(),
            enabled: true,
            profile: StageProfileConfig {
                monitor_off_enabled: true,
                monitor_off_min: 7,
                ..Default::default()
            },
            ..Default::default()
        });
        let mut raw = hsr_tick();
        raw.apps.push(AppLiveMetric {
            app_key: "discord".into(),
            name: "Discord".into(),
            exe_name: "Discord.exe".into(),
            is_foreground: false,
            ..Default::default()
        });
        let out = tick_game(&mut IdlePolicyEngine::new(), &policy, &mut raw, 420);
        assert!(out.actions.is_empty());
        assert!(out.keep_awake_required);
        assert_eq!(out.status.active_profile_id, "app-override");
        assert_eq!(out.status.display_blockers[0].kind, "game_activity");

        // An explicit override matching the foreground game itself still wins.
        policy.idle_policy.app_overrides.push(AppStageOverride {
            app_key: "honkai-star-rail".into(),
            enabled: true,
            profile: StageProfileConfig {
                monitor_off_enabled: true,
                monitor_off_min: 7,
                ..Default::default()
            },
            ..Default::default()
        });
        let fg_override = tick_game(&mut IdlePolicyEngine::new(), &policy, &mut raw, 420);
        assert_eq!(fg_override.actions, vec![IdleAction::TriggerMonitorOff]);
        assert!(!fg_override.keep_awake_required);
        assert!(fg_override.status.display_blockers.is_empty());
    }

    #[test]
    fn pid_creation_lifetime_change_or_unknown_drops_game_grace() {
        let policy = eco_settings();
        let mut raw = hsr_tick();
        let mut engine = IdlePolicyEngine::new();
        assert!(tick_game(&mut engine, &policy, &mut raw, 100).keep_awake_required);

        // Same app_key and PID but different creation lifetime drops grace immediately.
        {
            let activity = raw.foreground_process_activity.as_mut().unwrap();
            activity.pid_creation_filetime = Some(999_999);
            activity.cpu_pct = Some(0.5);
            activity.gpu_3d_pct = Some(0.5);
        }
        let changed = tick_game(&mut engine, &policy, &mut raw, 102);
        assert!(!changed.keep_awake_required);
        assert!(changed.status.display_blockers.is_empty());

        // Re-arm with known creation lifetime, then lose creation lifetime -> drops immediately
        // and cannot start or renew even with strong CPU/3D readings.
        raw = hsr_tick();
        assert!(tick_game(&mut engine, &policy, &mut raw, 110).keep_awake_required);
        raw.foreground_process_activity.as_mut().unwrap().pid_creation_filetime = None;
        let unknown = tick_game(&mut engine, &policy, &mut raw, 112);
        assert!(!unknown.keep_awake_required);
        assert!(unknown.status.display_blockers.is_empty());
    }

    fn mk_schedule(start: &str, end: &str, days: Vec<u8>) -> KeepAwakeSchedule {
        KeepAwakeSchedule {
            id: "s1".into(),
            name: "Học bài".into(),
            enabled: true,
            start_time: start.into(),
            end_time: end.into(),
            days_of_week: days,
        }
    }

    fn advance_until(
        engine: &mut IdlePolicyEngine,
        pa: &PowerAutomationSettings,
        start_ms: i64,
        end_ms: i64,
        base_idle_sec: f64,
        display_off_confirmed: bool,
        start_sec_of_day: u32,
    ) -> IdleTickOutput {
        let mut t = start_ms;
        let step_ms = 10_000_i64;
        loop {
            t = (t + step_ms).min(end_ms);
            let elapsed_s = (t - start_ms) as f64 / 1000.0;
            let raw = RawSensorTick {
                ts: t,
                idle_sec: base_idle_sec + elapsed_s,
                display_off_confirmed,
                ..Default::default()
            };
            let out = engine.tick_at_local_time(
                &raw,
                pa,
                t,
                1,
                (start_sec_of_day + elapsed_s as u32) % 86_400,
            );
            if t >= end_ms {
                return out;
            }
        }
    }

    #[test]
    fn parses_hhmm_and_handles_cross_midnight_schedules() {
        assert_eq!(parse_hhmm_minutes("00:00"), Some(0));
        assert_eq!(parse_hhmm_minutes("22:30"), Some(1350));
        assert_eq!(parse_hhmm_minutes("24:00"), None);
        assert_eq!(parse_hhmm_minutes("9:30"), None);

        let night = mk_schedule("22:30", "01:30", vec![1]); // Monday night into Tuesday morning
        // Monday 23:00 -> active, 2h30m = 9000s remaining
        assert_eq!(is_schedule_active_at(&night, 1, 23 * 3600), Some(9000));
        // Tuesday 01:00 -> active via previous weekday (Monday), 30m = 1800s remaining
        assert_eq!(is_schedule_active_at(&night, 2, 3600), Some(1800));
        // Tuesday 01:30 -> inactive
        assert_eq!(is_schedule_active_at(&night, 2, 5400), None);
        // Wednesday 01:00 -> inactive (Tuesday was not enabled)
        assert_eq!(is_schedule_active_at(&night, 3, 3600), None);
    }

    #[test]
    fn unions_overlapping_schedules_and_oneshot() {
        let s1 = mk_schedule("19:00", "21:00", vec![1]);
        let s2 = mk_schedule("20:30", "21:30", vec![1]);
        let now_ms = 1_000_000;
        let eval = evaluate_keep_awake_union(
            &[s1, s2],
            Some(now_ms + 3_600_000), // 19:30 -> 20:30
            Some("Chép bài"),
            now_ms,
            1,
            19 * 3600 + 1800, // 19:30
        );
        assert!(eval.active);
        assert!(eval.oneshot_active);
        assert_eq!(eval.remaining_sec, 7200); // union extends to 21:30
    }

    #[test]
    fn reset_semantics_restart_full_countdown_after_blocker_clears() {
        let mut engine = IdlePolicyEngine::new();
        let mut pa = PowerAutomationSettings::default();
        pa.idle_policy.use_custom_policy = true;
        pa.idle_policy.profiles.default.monitor_off_min = 7;
        pa.idle_policy.keep_awake_apps.push(KeepAwakeAppRule {
            app_key: "spotify".into(),
            name: "Spotify".into(),
            exe_hint: "Spotify.exe".into(),
            enabled: true,
            allow_audio: true,
            allow_video: false,
            allow_presentation: false,
        });

        let playing = RawSensorTick {
            ts: 100_000,
            idle_sec: 900.0, // OS idle is already 15 min
            media_activity: vec![AppMediaActivitySample {
                app_key: "spotify".into(),
                name: "Spotify".into(),
                audio_active: true,
                audio_peak: 0.25,
                audio_muted: false,
                window_visible: false,
                ..Default::default()
            }],
            ..Default::default()
        };
        let r1 = engine.tick_at_local_time(&playing, &pa, 100_000, 1, 12 * 3600);
        assert_eq!(r1.status.stage, "keeping_awake");
        assert!(r1.keep_awake_required);
        assert_eq!(r1.status.effective_display_idle_sec, 0.0);

        // Music pauses -> MUST reset countdown to 0 (full 420s), NOT turn off immediately!
        let paused = RawSensorTick {
            ts: 102_000,
            idle_sec: 902.0,
            ..Default::default()
        };
        let r2 = engine.tick_at_local_time(&paused, &pa, 102_000, 1, 12 * 3600 + 2);
        assert_eq!(r2.status.stage, "counting_to_monitor_off");
        assert!(r2.actions.is_empty());
        assert_eq!(r2.status.seconds_until_next_action, Some(420));

        // 419s later in realistic <=10s ticks: still counting
        let r3 = advance_until(
            &mut engine,
            &pa,
            102_000,
            102_000 + 419_000,
            902.0,
            false,
            12 * 3600 + 2,
        );
        assert!(r3.actions.is_empty());

        // 420s later: triggers monitor off
        let r4 = engine.tick_at_local_time(
            &RawSensorTick {
                ts: 102_000 + 420_000,
                idle_sec: 1322.0,
                ..Default::default()
            },
            &pa,
            102_000 + 420_000,
            1,
            12 * 3600 + 422,
        );
        assert!(r4.actions.contains(&IdleAction::TriggerMonitorOff));
    }

    #[test]
    fn stage_relative_skip_sleep_shutdown_waits_for_display_confirm_and_120s_countdown() {
        let mut engine = IdlePolicyEngine::new();
        let mut pa = PowerAutomationSettings::default();
        pa.idle_policy.use_custom_policy = true;
        pa.idle_policy.dry_run = false;
        pa.idle_policy.protect_unsaved_work = true;
        pa.idle_policy.profiles.default = StageProfileConfig {
            monitor_off_enabled: true,
            monitor_off_min: 7,
            sleep_enabled: false,
            sleep_after_min: 20,
            shutdown_enabled: true,
            shutdown_after_min: 30,
        };

        // Minute 7: sends monitor off
        let t0 = 1_000_000;
        let _ = engine.tick_at_local_time(
            &RawSensorTick {
                ts: t0,
                idle_sec: 420.0,
                ..Default::default()
            },
            &pa,
            t0,
            1,
            10 * 3600,
        );
        assert_eq!(engine.stage, IdleStage::MonitorOffPendingConfirm);

        // 10 min unconfirmed: Stage 2 MUST NOT start counting yet
        let unconf = advance_until(
            &mut engine,
            &pa,
            t0,
            t0 + 600_000,
            420.0,
            false,
            10 * 3600,
        );
        assert_eq!(unconf.status.stage, "monitor_off_pending_confirm");
        assert!(unconf.actions.is_empty());

        // Confirmed now -> starts full 30 min stage 2 timer
        let t_conf = t0 + 602_000;
        let conf = engine.tick_at_local_time(
            &RawSensorTick {
                ts: t_conf,
                idle_sec: 1022.0,
                display_off_confirmed: true,
                ..Default::default()
            },
            &pa,
            t_conf,
            1,
            10 * 3600 + 602,
        );
        assert_eq!(conf.status.stage, "monitor_off_confirmed");
        assert_eq!(conf.status.seconds_until_next_action, Some(1800));

        // At +28 min -> enters 120s cancellable shutdown countdown
        let cd = advance_until(
            &mut engine,
            &pa,
            t_conf,
            t_conf + 28 * 60_000,
            1022.0,
            true,
            10 * 3600 + 602,
        );
        assert_eq!(cd.status.stage, "countdown_shutdown");
        assert_eq!(
            cd.status
                .pending_countdown
                .as_ref()
                .map(|c| c.command_preview.as_str()),
            Some("shutdown.exe /s /t 0")
        );

        // At +30 min -> emits TriggerShutdownNonForced
        let fire = advance_until(
            &mut engine,
            &pa,
            t_conf + 28 * 60_000,
            t_conf + 30 * 60_000,
            2702.0,
            true,
            10 * 3600 + 2282,
        );
        assert!(fire.actions.contains(&IdleAction::TriggerShutdownNonForced));
    }

    #[test]
    fn snooze_shifts_deadline_by_exact_15_minutes_and_cancel_latches_episode() {
        let mut engine = IdlePolicyEngine::new();
        let mut pa = PowerAutomationSettings::default();
        pa.idle_policy.use_custom_policy = true;
        pa.idle_policy.profiles.default = StageProfileConfig {
            monitor_off_enabled: true,
            monitor_off_min: 1,
            sleep_enabled: false,
            sleep_after_min: 1,
            shutdown_enabled: true,
            shutdown_after_min: 5,
        };
        let t0 = 5_000_000;
        let _ = engine.tick_at_local_time(
            &RawSensorTick {
                ts: t0,
                idle_sec: 60.0,
                ..Default::default()
            },
            &pa,
            t0,
            1,
            10 * 3600,
        );
        let t_conf = t0 + 1000;
        let _ = engine.tick_at_local_time(
            &RawSensorTick {
                ts: t_conf,
                idle_sec: 61.0,
                display_off_confirmed: true,
                ..Default::default()
            },
            &pa,
            t_conf,
            1,
            10 * 3600 + 1,
        );
        // Enter countdown at +3 min
        let _ = advance_until(
            &mut engine,
            &pa,
            t_conf,
            t_conf + 180_000,
            61.0,
            true,
            10 * 3600 + 1,
        );
        assert_eq!(engine.stage, IdleStage::CountdownShutdown);
        assert!(engine.snooze_countdown(15));
        let after_snooze = engine.tick_at_local_time(
            &RawSensorTick {
                ts: t_conf + 181_000,
                idle_sec: 242.0,
                display_off_confirmed: true,
                ..Default::default()
            },
            &pa,
            t_conf + 181_000,
            1,
            10 * 3600 + 182,
        );
        assert_eq!(after_snooze.status.stage, "monitor_off_confirmed");
        // Original deadline was 300s + 900s snooze = 1200s; at 181s elapsed -> 1019s remaining
        assert_eq!(after_snooze.status.seconds_until_next_action, Some(1019));

        // Re-enter countdown and cancel
        let _ = advance_until(
            &mut engine,
            &pa,
            t_conf + 181_000,
            t_conf + 1081_000,
            242.0,
            true,
            10 * 3600 + 182,
        );
        assert_eq!(engine.stage, IdleStage::CountdownShutdown);
        assert!(engine.cancel_countdown());
        let after_cancel = advance_until(
            &mut engine,
            &pa,
            t_conf + 1081_000,
            t_conf + 1300_000,
            1142.0,
            true,
            10 * 3600 + 1082,
        );
        assert!(after_cancel.actions.is_empty());
        assert_eq!(after_cancel.status.next_action, None);
    }

    #[test]
    fn wake_or_clock_jump_with_large_os_idle_never_fires_immediate_action() {
        let mut engine = IdlePolicyEngine::new();
        let mut pa = PowerAutomationSettings::default();
        pa.idle_policy.use_custom_policy = true;
        pa.idle_policy.profiles.default = StageProfileConfig {
            monitor_off_enabled: true,
            monitor_off_min: 7,
            sleep_enabled: false,
            sleep_after_min: 20,
            shutdown_enabled: true,
            shutdown_after_min: 30,
        };

        let t0 = 1_000_000;
        let _ = engine.tick_at_local_time(
            &RawSensorTick {
                ts: t0,
                idle_sec: 120.0,
                ..Default::default()
            },
            &pa,
            t0,
            1,
            10 * 3600,
        );

        // Simulate OS wake gap (+30 min) with large raw OS idle_sec (3600s) -> must NOT fire immediately
        let after_wake = engine.tick_at_local_time(
            &RawSensorTick {
                ts: t0 + 30 * 60_000,
                idle_sec: 3600.0,
                display_off_confirmed: false,
                ..Default::default()
            },
            &pa,
            t0 + 30 * 60_000,
            1,
            10 * 3600 + 1800,
        );
        assert!(after_wake.actions.is_empty());

        // Simulate backward clock jump (-60s) from confirmed stage -> must reset safely to Active, never fire
        engine.stage = IdleStage::MonitorOffConfirmed;
        let after_back = engine.tick_at_local_time(
            &RawSensorTick {
                ts: t0 + 29 * 60_000,
                idle_sec: 3600.0,
                display_off_confirmed: true,
                ..Default::default()
            },
            &pa,
            t0 + 29 * 60_000,
            1,
            10 * 3600 + 1740,
        );
        assert!(after_back.actions.is_empty());
        assert_eq!(after_back.status.stage, "counting_to_monitor_off");
        assert_eq!(after_back.status.effective_display_idle_sec, 0.0);
        assert_eq!(after_back.status.seconds_until_next_action, Some(420));
    }

    #[test]
    fn global_or_unattributed_video_decode_never_falsely_keeps_idle_browser_awake() {
        let keep_awake_apps = vec![KeepAwakeAppRule {
            app_key: "opera".into(),
            name: "Opera GX".into(),
            exe_hint: "opera.exe".into(),
            enabled: true,
            allow_audio: true,
            allow_video: true,
            allow_presentation: true,
        }];
        let media = vec![
            AppMediaActivitySample {
                app_key: "opera".into(),
                name: "Opera GX".into(),
                window_visible: true,
                video_decode_pct: 25.0,
                video_decode_attributed: false, // unattributed global decode must NOT trigger
                ..Default::default()
            },
            AppMediaActivitySample {
                app_key: "vlc".into(),
                name: "VLC".into(),
                window_visible: true,
                video_decode_pct: 30.0,
                video_decode_attributed: true, // unrelated app not in keep_awake_apps
                ..Default::default()
            },
        ];
        let keep_awake = KeepAwakeWindowEval {
            active: false,
            active_until_ms: None,
            remaining_sec: 0,
            matched_schedule_names: Vec::new(),
            oneshot_active: false,
            oneshot_label: None,
        };
        let profile = StageProfileConfig::default();
        let cap = SleepToShutdownCapability::default();
        let safety = evaluate_safety_dominance(&SafetyDominanceInput {
            profile: &profile,
            keep_awake_window: &keep_awake,
            keep_awake_apps: &keep_awake_apps,
            media_activity: &media,
            presentation_mode_active: false,
            foreground_app_key: "opera",
            apps: &[],
            gpu_video_encode_pct: 0.0,
            protect_unsaved_work: true,
            block_on_ambiguous_workload: true,
            unsaved_work_app_keys: &[],
            ambiguous_workload_active: false,
            ambiguous_workload_label: None,
            ambiguous_workload_keys: &[],
            manual_monitor_off_latched: false,
            sleep_to_shutdown_capability: &cap,
        });
        assert!(safety.allow_monitor_off);
        assert!(safety.display_blockers.is_empty());

        // Contrast: genuine per-PID attributed video decode on Opera DOES keep awake
        let attributed_media = vec![AppMediaActivitySample {
            app_key: "opera".into(),
            name: "Opera GX".into(),
            window_visible: true,
            video_decode_pct: 12.0,
            video_decode_attributed: true,
            ..Default::default()
        }];
        let safety_attr = evaluate_safety_dominance(&SafetyDominanceInput {
            profile: &profile,
            keep_awake_window: &keep_awake,
            keep_awake_apps: &keep_awake_apps,
            media_activity: &attributed_media,
            presentation_mode_active: false,
            foreground_app_key: "opera",
            apps: &[],
            gpu_video_encode_pct: 0.0,
            protect_unsaved_work: true,
            block_on_ambiguous_workload: true,
            unsaved_work_app_keys: &[],
            ambiguous_workload_active: false,
            ambiguous_workload_label: None,
            ambiguous_workload_keys: &[],
            manual_monitor_off_latched: false,
            sleep_to_shutdown_capability: &cap,
        });
        assert!(!safety_attr.allow_monitor_off);
        assert_eq!(safety_attr.display_blockers[0].kind, "media_video");
    }

    #[test]
    fn static_f11_fullscreen_browser_never_triggers_presentation_keep_awake() {
        let keep_awake_apps = vec![KeepAwakeAppRule {
            app_key: "opera".into(),
            name: "Opera GX".into(),
            exe_hint: "opera.exe".into(),
            enabled: true,
            allow_audio: true,
            allow_video: true,
            allow_presentation: true,
        }];
        let apps = vec![AppLiveMetric {
            app_key: "opera".into(),
            name: "Opera GX".into(),
            exe_name: "opera.exe".into(),
            is_foreground: true,
            category: Some("browser".into()),
            ..Default::default()
        }];
        let media = vec![AppMediaActivitySample {
            app_key: "opera".into(),
            name: "Opera GX".into(),
            window_visible: true,
            is_presentation_window: false,
            gsmtc_playing: false,
            audio_active: false,
            video_decode_pct: 0.0,
            video_decode_attributed: false,
            ..Default::default()
        }];
        let keep_awake = KeepAwakeWindowEval {
            active: false,
            active_until_ms: None,
            remaining_sec: 0,
            matched_schedule_names: Vec::new(),
            oneshot_active: false,
            oneshot_label: None,
        };
        let profile = StageProfileConfig::default();
        let cap = SleepToShutdownCapability::default();
        let safety = evaluate_safety_dominance(&SafetyDominanceInput {
            profile: &profile,
            keep_awake_window: &keep_awake,
            keep_awake_apps: &keep_awake_apps,
            media_activity: &media,
            presentation_mode_active: false,
            foreground_app_key: "opera",
            apps: &apps,
            gpu_video_encode_pct: 0.0,
            protect_unsaved_work: true,
            block_on_ambiguous_workload: true,
            unsaved_work_app_keys: &[],
            ambiguous_workload_active: false,
            ambiguous_workload_label: None,
            ambiguous_workload_keys: &[],
            manual_monitor_off_latched: false,
            sleep_to_shutdown_capability: &cap,
        });
        assert!(safety.allow_monitor_off);
        assert!(safety.display_blockers.is_empty());
    }
}

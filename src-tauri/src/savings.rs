use crate::app_catalog::canonicalize_app_identity;
use crate::types::{BaselineProfileState, WorkloadBucketStats};

pub fn workload_bucket_label(id: &str) -> &'static str {
    match id {
        "afk-idle" => "Chờ / AFK",
        "desktop-light" => "Làm việc nhẹ",
        "game-menu-idle" => "Game đứng menu / Idle 3D",
        "game-medium" => "Tải vừa / Khám phá",
        "game-heavy" => "Chiến đấu / Tải nặng",
        _ => "Làm việc nhẹ",
    }
}

pub fn classify_workload_bucket(
    cpu_util_pct: f64,
    gpu_util_pct: f64,
    user_active: bool,
    foreground_app_key: Option<&str>,
) -> &'static str {
    let cpu = cpu_util_pct.clamp(0.0, 100.0);
    let gpu = gpu_util_pct.clamp(0.0, 100.0);

    if gpu >= 82.0 || cpu >= 70.0 {
        return "game-heavy";
    }
    if gpu >= 55.0 || cpu >= 35.0 {
        return "game-medium";
    }
    if gpu >= 20.0 {
        return "game-menu-idle";
    }
    if let Some(fg) = foreground_app_key {
        if let Some(canon) = canonicalize_app_identity(fg, None, None) {
            if canon.is_game {
                return "game-menu-idle";
            }
        }
    }
    if !user_active && cpu < 10.0 && gpu < 10.0 {
        return "afk-idle";
    }
    "desktop-light"
}

#[derive(Debug, Clone, Copy)]
pub struct TelemetryPoint {
    pub wall_watts: f64,
    pub cpu_watts: f64,
    pub gpu_watts: f64,
    pub display_watts: f64,
    pub cpu_util_pct: f64,
    pub gpu_util_pct: f64,
    pub ts: i64,
}

fn merge_stats(prev: Option<&WorkloadBucketStats>, sample: TelemetryPoint) -> WorkloadBucketStats {
    match prev {
        None => WorkloadBucketStats {
            avg_wall_watts: sample.wall_watts,
            avg_cpu_watts: sample.cpu_watts,
            avg_gpu_watts: sample.gpu_watts,
            avg_display_watts: sample.display_watts,
            avg_cpu_util: sample.cpu_util_pct,
            avg_gpu_util: sample.gpu_util_pct,
            samples: 1,
            last_updated_ts: sample.ts,
        },
        Some(p) if p.samples == 0 => WorkloadBucketStats {
            avg_wall_watts: sample.wall_watts,
            avg_cpu_watts: sample.cpu_watts,
            avg_gpu_watts: sample.gpu_watts,
            avg_display_watts: sample.display_watts,
            avg_cpu_util: sample.cpu_util_pct,
            avg_gpu_util: sample.gpu_util_pct,
            samples: 1,
            last_updated_ts: sample.ts,
        },
        Some(p) => {
            let next_samples = p.samples + 1;
            let alpha = (1.0 / (next_samples.min(40) as f64)).max(0.025);
            let mix = |old: f64, new_v: f64| old * (1.0 - alpha) + new_v * alpha;
            WorkloadBucketStats {
                avg_wall_watts: mix(p.avg_wall_watts, sample.wall_watts),
                avg_cpu_watts: mix(p.avg_cpu_watts, sample.cpu_watts),
                avg_gpu_watts: mix(p.avg_gpu_watts, sample.gpu_watts),
                avg_display_watts: mix(p.avg_display_watts, sample.display_watts),
                avg_cpu_util: mix(p.avg_cpu_util, sample.cpu_util_pct),
                avg_gpu_util: mix(p.avg_gpu_util, sample.gpu_util_pct),
                samples: next_samples,
                last_updated_ts: sample.ts,
            }
        }
    }
}

pub fn observe_baseline_sample(
    profile: &mut BaselineProfileState,
    bucket_id: &str,
    app_key: Option<&str>,
    sample: TelemetryPoint,
) {
    if !sample.wall_watts.is_finite() || sample.wall_watts < 20.0 {
        return;
    }
    let merged = merge_stats(profile.buckets.get(bucket_id), sample);
    profile.buckets.insert(bucket_id.to_string(), merged);

    if let Some(ak) = app_key {
        if !ak.is_empty() {
            let ab_key = format!("{ak}|{bucket_id}");
            let ab_merged = merge_stats(profile.app_buckets.get(&ab_key), sample);
            profile.app_buckets.insert(ab_key, ab_merged);
            if profile.app_buckets.len() > 60 {
                let mut pairs: Vec<(String, i64)> = profile
                    .app_buckets
                    .iter()
                    .map(|(k, v)| (k.clone(), v.last_updated_ts))
                    .collect();
                pairs.sort_by_key(|(_, ts)| *ts);
                let remove_count = pairs.len().saturating_sub(60);
                for (k, _) in pairs.into_iter().take(remove_count) {
                    profile.app_buckets.remove(&k);
                }
            }
        }
    }
}

pub fn observe_setup_sample(
    profile: &mut BaselineProfileState,
    bucket_id: &str,
    sample: TelemetryPoint,
) {
    if !sample.wall_watts.is_finite() || sample.wall_watts < 20.0 {
        return;
    }
    let merged = merge_stats(profile.setup_buckets.get(bucket_id), sample);
    profile.setup_buckets.insert(bucket_id.to_string(), merged);
}

fn monitor_hz_factor(hz: u32) -> f64 {
    if hz >= 240 {
        1.24
    } else if hz >= 165 {
        1.18
    } else if hz >= 120 {
        1.10
    } else {
        1.0
    }
}

#[derive(Debug, Clone, Copy)]
pub struct MitigatedAppDeltaInput {
    pub pre_watts: f64,
    pub live_watts: f64,
}

#[derive(Debug, Clone)]
pub struct TickSavingsEvaluation {
    pub bucket_id: String,
    pub bucket_label: String,
    pub calibration_source: String,
    pub baseline_wall_watts: f64,
    pub saved_watts_total: f64,
    pub mode_and_hz_watts: f64,
    pub app_mitigation_watts: f64,
    pub monitor_off_watts: f64,
}

const MIN_CALIBRATED_SAMPLES: u64 = 6;

pub struct SavingsEvalInput<'a> {
    pub actual_wall_watts: f64,
    pub cpu_watts: f64,
    pub display_watts: f64,
    pub cpu_util_pct: f64,
    pub gpu_util_pct: f64,
    pub user_active: bool,
    pub foreground_app_key: Option<&'a str>,
    pub psu_efficiency: f64,
    pub effective_mode: &'a str,
    pub active_power_plan: &'a str,
    pub current_refresh_hz: u32,
    pub max_refresh_hz: u32,
    pub monitor_off_by_saver: bool,
    pub expected_monitor_on_watts: f64,
    pub mitigated_apps: &'a [MitigatedAppDeltaInput],
    pub profile: &'a BaselineProfileState,
}

pub fn evaluate_tick_savings(input: &SavingsEvalInput<'_>) -> TickSavingsEvaluation {
    let bucket_id = classify_workload_bucket(
        input.cpu_util_pct,
        input.gpu_util_pct,
        input.user_active,
        input.foreground_app_key,
    );
    let bucket_label = workload_bucket_label(bucket_id);
    let eff = input.psu_efficiency.clamp(0.75, 0.98);

    let raw_app_w: f64 = input
        .mitigated_apps
        .iter()
        .map(|m| (m.pre_watts - m.live_watts.max(0.0)).max(0.0))
        .sum();

    let raw_mon_off_w = if input.monitor_off_by_saver {
        let on_w = if input.expected_monitor_on_watts > 5.0 {
            input.expected_monitor_on_watts
        } else {
            45.0
        };
        (on_w - input.display_watts).max(0.0)
    } else {
        0.0
    };

    let safe_max_hz = input.max_refresh_hz.max(input.current_refresh_hz).max(60);
    let safe_cur_hz = input.current_refresh_hz.max(50);
    let hz_reduced = !input.monitor_off_by_saver && safe_cur_hz + 5 < safe_max_hz;
    let plan_reduced = input.effective_mode != "freedom" && input.active_power_plan != "high";
    let mode_lever_active = input.effective_mode != "freedom" && (hz_reduced || plan_reduced);

    if !mode_lever_active && raw_app_w < 0.2 && raw_mon_off_w < 1.0 {
        return TickSavingsEvaluation {
            bucket_id: bucket_id.into(),
            bucket_label: bucket_label.into(),
            calibration_source: "at-baseline".into(),
            baseline_wall_watts: input.actual_wall_watts,
            saved_watts_total: 0.0,
            mode_and_hz_watts: 0.0,
            app_mitigation_watts: 0.0,
            monitor_off_watts: 0.0,
        };
    }

    let mut comp_mode_hz_w = 0.0;
    if hz_reduced {
        let cur_f = monitor_hz_factor(safe_cur_hz);
        let max_f = monitor_hz_factor(safe_max_hz);
        let mon_w = input.display_watts.max(15.0);
        comp_mode_hz_w += (mon_w * (max_f / cur_f - 1.0)).max(0.0);
        let hz_span_frac = ((safe_max_hz - safe_cur_hz) as f64 / 120.0).min(1.0);
        let gpu_headroom = if input.gpu_util_pct < 60.0 { 5.5 } else { 2.0 };
        comp_mode_hz_w += (gpu_headroom * hz_span_frac) / eff;
    }
    if plan_reduced {
        let cpu_factor = if input.active_power_plan == "saver" {
            if bucket_id == "game-heavy" { 0.08 } else { 0.16 }
        } else if bucket_id == "game-heavy" {
            0.03
        } else {
            0.07
        };
        comp_mode_hz_w += (input.cpu_watts.max(0.0) * cpu_factor) / eff;
    }

    let app_ref = input
        .foreground_app_key
        .and_then(|ak| {
            if ak.is_empty() {
                None
            } else {
                input.profile.app_buckets.get(&format!("{ak}|{bucket_id}"))
            }
        })
        .filter(|s| s.samples >= MIN_CALIBRATED_SAMPLES);

    let global_ref = input
        .profile
        .buckets
        .get(bucket_id)
        .filter(|s| s.samples >= MIN_CALIBRATED_SAMPLES);

    let (chosen_ref, cal_source) = if let Some(r) = app_ref {
        (Some(r), "app-bucket-calibrated")
    } else if let Some(r) = global_ref {
        (Some(r), "bucket-calibrated")
    } else {
        (None, "sensor-component")
    };

    let mut saved_total = raw_mon_off_w + raw_app_w + comp_mode_hz_w;
    if let Some(r) = chosen_ref {
        let load_shift = ((input.cpu_util_pct - r.avg_cpu_util) * 0.55
            + (input.gpu_util_pct - r.avg_gpu_util) * 0.95)
            .clamp(-35.0, 35.0);
        let expected_no_setup = (r.avg_wall_watts + load_shift).max(input.actual_wall_watts);
        let empirical_delta = (expected_no_setup - input.actual_wall_watts).max(0.0);
        let physical_ceiling = raw_mon_off_w + raw_app_w + 75.0;
        let direct_floor = raw_mon_off_w + raw_app_w * 0.85;
        saved_total = empirical_delta.clamp(direct_floor, physical_ceiling);
    }

    let mon_off_w = saved_total.min(raw_mon_off_w);
    let rem = (saved_total - mon_off_w).max(0.0);
    let app_w = rem.min(raw_app_w);
    let mode_w = (rem - app_w).max(0.0);

    let r1 = |v: f64| (v * 10.0).round() / 10.0;
    TickSavingsEvaluation {
        bucket_id: bucket_id.into(),
        bucket_label: bucket_label.into(),
        calibration_source: cal_source.into(),
        baseline_wall_watts: r1(input.actual_wall_watts + saved_total),
        saved_watts_total: r1(saved_total),
        mode_and_hz_watts: r1(mode_w),
        app_mitigation_watts: r1(app_w),
        monitor_off_watts: r1(mon_off_w),
    }
}

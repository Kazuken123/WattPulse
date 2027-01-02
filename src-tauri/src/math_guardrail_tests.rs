//! Mandatory Math Proof & Cross-Engine Parity Guardrail Tests for WattPulse (Rust).
//!
//! Verifies:
//! 1. Shared golden vectors (`tests/fixtures/math-parity-vectors.json`) for 100% TS <-> Rust parity.
//! 2. Property-based invariants across tariff, budget inverse, adaptive daily caps, PSU curve,
//!    counterfactual savings decomposition, EWMA baseline, SRUM unit conversions, and CPU thermal MSR/SMN decoding.

use chrono::NaiveDate;
use serde::Deserialize;

use crate::savings::{
    evaluate_tick_savings, observe_baseline_sample, MitigatedAppDeltaInput, SavingsEvalInput,
    TelemetryPoint,
};
use crate::sleep::{
    active_avg_watts, compute_laptop_sleep_wall_kwh, compute_live_tick_encroachment,
    reconcile_hour_bucket_sleep_and_active, reconcile_smart_plug_sleep_gap,
    resolve_sleep_wall_power, smart_plug_sleep_sanity_bounds, split_sleep_category_kwh,
    LaptopSleepEnergyInput, PlugCounterKind, SleepPowerModelInput, SleepState,
    SmartPlugSleepGapInput,
};
use crate::srum::parse_srum_csv;
use crate::tariff::{
    calculate_pc_electricity_cost, compute_budget_progress, compute_psu_efficiency_at_load,
    get_billing_cycle_for_date, get_marginal_rate_vnd_per_kwh, resolve_mode_target_hz,
    solve_monthly_kwh_for_vnd_budget, EVN_5_TIER_2026, EVN_6_TIER_LEGACY,
};
use crate::types::{AppSettings, BaselineProfileState};

const PARITY_VECTORS_JSON: &str = include_str!("../../tests/fixtures/math-parity-vectors.json");

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ParityFixtures {
    thermal_chart_vectors: Vec<ThermalChartVector>,
    system_keep_awake_vectors: Vec<SystemKeepAwakeVector>,
    tariff_vectors: Vec<TariffVector>,
    budget_inverse_vectors: Vec<BudgetInverseVector>,
    psu_vectors: Vec<PsuVector>,
    refresh_hz_vectors: Vec<RefreshHzVector>,
    savings_vectors: Vec<SavingsVector>,
    sleep_power_vectors: Vec<SleepPowerVector>,
    laptop_sleep_vectors: Vec<LaptopSleepVector>,
    smart_plug_sleep_vectors: Vec<SmartPlugSleepVector>,
    idle_schedule_vectors: Vec<IdleScheduleVector>,
    idle_timeline_vectors: Vec<IdleTimelineVector>,
    idle_safety_dominance_vectors: Vec<IdleSafetyDominanceVector>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ThermalChartVector {
    age_ms: i64,
    c: f64,
    limits: (f64, f64),
    x: f64,
    y: f64,
}

#[test]
fn thermal_chart_parity_and_projection_invariants() {
    use crate::thermal_history::{bounds, project, WINDOW_MS};
    use crate::types::{ThermalHistory, ThermalSample};
    let fixtures: ParityFixtures = serde_json::from_str(PARITY_VECTORS_JSON).unwrap();
    for v in fixtures.thermal_chart_vectors {
        let mut h = ThermalHistory::default();
        h.samples.push_back(ThermalSample { ts: 1, cpu_c: Some(v.c), gpu_c: None });
        assert_eq!(bounds(&h), v.limits);
        let (x, y) = project(v.age_ms, v.c, v.limits);
        assert!((x - v.x).abs() < 1e-12 && (y - v.y).abs() < 1e-12);
    }
    for i in 10..=1300 {
        let (cpu, gpu) = (i as f64 / 10.0, (1310 - i) as f64 / 10.0);
        let mut h = ThermalHistory::default();
        h.samples.push_back(ThermalSample { ts: 1, cpu_c: Some(cpu), gpu_c: Some(gpu) });
        let (low, high) = bounds(&h);
        assert!(low <= cpu.min(gpu) && high >= cpu.max(gpu) && high - low >= 80.);
        let age = i * 719 % WINDOW_MS;
        let (x, y) = project(age, cpu, (low, high));
        assert!((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y));
        assert!(((1. - x) * WINDOW_MS as f64 - age as f64).abs() < 1e-9);
        assert!((high - y * (high - low) - cpu).abs() < 1e-12);
    }
}

#[derive(Deserialize)]
struct SystemKeepAwakeVector {
    name: String,
    ticks: Vec<SystemKeepAwakeTick>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SystemKeepAwakeTick {
    ms: i64,
    enabled: Option<bool>,
    opt_in: Option<bool>,
    dry_run: Option<bool>,
    #[serde(default)]
    samples: Vec<crate::types::ComputeProcessSample>,
    lease_ms: u64,
}

#[test]
fn system_keep_awake_cross_engine_parity() {
    use crate::system_keep_awake::{policy_enabled, SystemKeepAwakePolicy};
    use crate::types::IdleAutomationPolicy;

    let fixtures: ParityFixtures = serde_json::from_str(PARITY_VECTORS_JSON).unwrap();
    for vector in fixtures.system_keep_awake_vectors {
        let mut state = SystemKeepAwakePolicy::default();
        for tick in vector.ticks {
            let config = IdleAutomationPolicy {
                enabled: tick.enabled.unwrap_or(true),
                keep_system_awake_for_compute: tick.opt_in.unwrap_or_default(),
                dry_run: tick.dry_run.unwrap_or_default(),
                ..Default::default()
            };
            assert_eq!(
                state.update(policy_enabled(&config), tick.ms, &tick.samples),
                tick.lease_ms,
                "{} at {}ms", vector.name, tick.ms
            );
        }
    }
}

#[test]
fn system_keep_awake_timing_and_load_properties() {
    use crate::system_keep_awake::SystemKeepAwakePolicy;
    use crate::types::ComputeProcessSample;

    for gap in [-100, 0, 999, 1000, 1500, 4999, 5000, 5001, 30_000] {
        for cpu_pct in [f64::NAN, f64::INFINITY, -8.0, 7.999, 8.0, 63.0, 100.0, 100.1] {
            for enabled in [false, true] {
                let mut state = SystemKeepAwakePolicy::default();
                let sample = [ComputeProcessSample {
                    pid: 1, exe_name: "ollama.exe".into(), cpu_pct,
                    creation_filetime: Some("01dc7c304d7cc001".into()),
                    ..Default::default()
                }];
                let first = 100_000;
                let second = first + gap;
                let eligible = enabled && (1000..=5000).contains(&gap) && (8.0..=100.0).contains(&cpu_pct);
                assert_eq!(state.update(true, first, &sample), 0);
                assert_eq!(state.update(enabled, second, &sample), if eligible { 5000 } else { 0 });
                assert_eq!(state.update(enabled, second + 5000, &[]), if eligible { 5000 } else { 0 });
                assert_eq!(state.update(enabled, second + 9999, &[]), u64::from(eligible));
                assert_eq!(state.update(enabled, second + 10999, &[]), 0);
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SleepPowerVector {
    name: String,
    state: String,
    ac_online: bool,
    enabled: bool,
    is_laptop: bool,
    custom_pc_sleep_watts: Option<f64>,
    calibrated_pc_sleep_watts: Option<f64>,
    external_monitor_count: u32,
    external_monitor_standby_watts: f64,
    expected_pc_watts: f64,
    expected_display_watts: f64,
    expected_total_watts: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LaptopSleepVector {
    name: String,
    ac_start: bool,
    ac_end: bool,
    batt_start_wh: Option<f64>,
    batt_end_wh: Option<f64>,
    standby_wall_watts: f64,
    dt_sec: f64,
    charger_efficiency: f64,
    expected_kwh: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SmartPlugSleepVector {
    name: String,
    counter_kind: String,
    c0_kwh: f64,
    c1_kwh: f64,
    same_local_day: bool,
    same_local_month: bool,
    month0_kwh: Option<f64>,
    month1_kwh: Option<f64>,
    dt_sec: f64,
    dt_post_midnight_sec: f64,
    other_strip_watts: f64,
    model_total_sleep_watts: f64,
    ext_display_standby_watts: f64,
    is_laptop: bool,
    sleep_state: String,
    prev_calibrated_pc_watts: Option<f64>,
    expected_used_plug: bool,
    expected_sleep_kwh: f64,
    expected_calibrated_pc_watts: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TariffVector {
    name: String,
    mode: String,
    baseline_kwh: f64,
    pc_kwh: f64,
    vat_percent: f64,
    fixed_rate_vnd: f64,
    expected_total_vnd: f64,
    expected_effective_rate: f64,
    expected_marginal_rate: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BudgetInverseVector {
    name: String,
    mode: String,
    baseline_kwh: f64,
    vat_percent: f64,
    fixed_rate_vnd: f64,
    target_vnd: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PsuVector {
    rated_eff: f64,
    dc_watts: f64,
    psu_rated_watts: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RefreshHzVector {
    mode: String,
    rates: Vec<u32>,
    expected: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MitigatedVec {
    pre_watts: f64,
    live_watts: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavingsVector {
    name: String,
    actual_wall_watts: f64,
    cpu_watts: f64,
    display_watts: f64,
    cpu_util_pct: f64,
    gpu_util_pct: f64,
    user_active: bool,
    psu_efficiency: f64,
    effective_mode: String,
    active_power_plan: String,
    current_refresh_hz: u32,
    max_refresh_hz: u32,
    monitor_off_by_saver: bool,
    expected_monitor_on_watts: f64,
    mitigated_apps: Vec<MitigatedVec>,
    expected_saved_total: Option<f64>,
    expected_calibration_source: String,
}

/// Deterministic XorShift64* PRNG for reproducible property testing without external crates.
struct Rng(u64);
impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed)
    }
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn f64_range(&mut self, lo: f64, hi: f64) -> f64 {
        let u = (self.next_u64() >> 11) as f64 / ((1u64 << 53) as f64);
        lo + u * (hi - lo)
    }
}

fn make_settings(mode: &str, baseline: f64, vat: f64, fixed_rate: f64) -> AppSettings {
    let mut s = AppSettings::default();
    s.tariff_mode = mode.to_string();
    s.household_baseline_kwh = baseline;
    s.vat_percent = vat;
    s.fixed_rate_vnd = fixed_rate;
    s
}

#[test]
fn parity_vectors_match_typescript_identically() {
    let fixtures: ParityFixtures =
        serde_json::from_str(PARITY_VECTORS_JSON).expect("valid math-parity-vectors.json");

    for v in &fixtures.tariff_vectors {
        let s = make_settings(&v.mode, v.baseline_kwh, v.vat_percent, v.fixed_rate_vnd);
        let bill = calculate_pc_electricity_cost(v.pc_kwh, &s);
        let marginal = get_marginal_rate_vnd_per_kwh(v.pc_kwh, &s);

        assert!(
            (bill.total_vnd - v.expected_total_vnd).abs() < 1e-4,
            "Tariff total mismatch on {}: got {}, expected {}",
            v.name,
            bill.total_vnd,
            v.expected_total_vnd
        );
        assert!(
            (bill.effective_rate_vnd_per_kwh - v.expected_effective_rate).abs() < 1e-4,
            "Effective rate mismatch on {}: got {}, expected {}",
            v.name,
            bill.effective_rate_vnd_per_kwh,
            v.expected_effective_rate
        );
        assert!(
            (marginal - v.expected_marginal_rate).abs() < 1e-4,
            "Marginal rate mismatch on {}: got {}, expected {}",
            v.name,
            marginal,
            v.expected_marginal_rate
        );
    }

    for v in &fixtures.budget_inverse_vectors {
        let s = make_settings(&v.mode, v.baseline_kwh, v.vat_percent, v.fixed_rate_vnd);
        let solved_kwh = solve_monthly_kwh_for_vnd_budget(v.target_vnd, &s);
        let bill = calculate_pc_electricity_cost(solved_kwh, &s);
        assert!(
            (bill.total_vnd - v.target_vnd).abs() < 1e-3,
            "Budget inverse round-trip mismatch on {}: got {}, expected {}",
            v.name,
            bill.total_vnd,
            v.target_vnd
        );
    }

    for v in &fixtures.psu_vectors {
        let eff = compute_psu_efficiency_at_load(v.rated_eff, v.dc_watts, v.psu_rated_watts);
        assert!((0.72..=0.96).contains(&eff));
    }

    for v in &fixtures.refresh_hz_vectors {
        assert_eq!(resolve_mode_target_hz(&v.mode, &v.rates), v.expected);
    }

    let profile = BaselineProfileState::default();
    for v in &fixtures.savings_vectors {
        let mitigated: Vec<MitigatedAppDeltaInput> = v
            .mitigated_apps
            .iter()
            .map(|m| MitigatedAppDeltaInput {
                pre_watts: m.pre_watts,
                live_watts: m.live_watts,
            })
            .collect();
        let res = evaluate_tick_savings(&SavingsEvalInput {
            actual_wall_watts: v.actual_wall_watts,
            cpu_watts: v.cpu_watts,
            display_watts: v.display_watts,
            cpu_util_pct: v.cpu_util_pct,
            gpu_util_pct: v.gpu_util_pct,
            user_active: v.user_active,
            foreground_app_key: None,
            psu_efficiency: v.psu_efficiency,
            effective_mode: &v.effective_mode,
            active_power_plan: &v.active_power_plan,
            current_refresh_hz: v.current_refresh_hz,
            max_refresh_hz: v.max_refresh_hz,
            monitor_off_by_saver: v.monitor_off_by_saver,
            expected_monitor_on_watts: v.expected_monitor_on_watts,
            mitigated_apps: &mitigated,
            profile: &profile,
        });

        assert_eq!(res.calibration_source, v.expected_calibration_source, "{}", v.name);
        if let Some(exp) = v.expected_saved_total {
            assert!((res.saved_watts_total - exp).abs() < 1e-9, "{}", v.name);
        }
        let part_sum =
            ((res.monitor_off_watts + res.app_mitigation_watts + res.mode_and_hz_watts) * 10.0)
                .round()
                / 10.0;
        assert!(
            (part_sum - res.saved_watts_total).abs() < 1e-9,
            "Savings decomposition conservation failed on {}: parts={} total={}",
            v.name,
            part_sum,
            res.saved_watts_total
        );
    }
}

#[test]
fn property_tariff_invariants_and_exact_budget_inverse() {
    let mut rng = Rng::new(0x5741_5454_5055_4C53);
    let modes = ["evn-5-tier", "evn-6-tier", "fixed"];

    for _ in 0..500 {
        let mode = modes[(rng.next_u64() as usize) % modes.len()];
        let baseline = rng.f64_range(0.0, 2000.0);
        let x1 = rng.f64_range(0.0, 2000.0);
        let dx = rng.f64_range(0.001, 2000.0);
        let vat = rng.f64_range(0.0, 20.0);
        let s = make_settings(mode, baseline, vat, 3500.0);

        let b1 = calculate_pc_electricity_cost(x1, &s);
        let b2 = calculate_pc_electricity_cost(x1 + dx, &s);

        // Non-negativity & strict monotonicity
        assert!(b1.total_vnd >= 0.0);
        assert!(b2.total_vnd > b1.total_vnd);

        // Telescoping additivity
        let s_next = make_settings(mode, baseline + x1, vat, 3500.0);
        let step = calculate_pc_electricity_cost(dx, &s_next);
        assert!((b1.total_vnd + step.total_vnd - b2.total_vnd).abs() < 1e-4);

        // Progressive convexity (higher baseline never lowers cost)
        let s_hi = make_settings(mode, baseline + 50.0, vat, 3500.0);
        let b_hi = calculate_pc_electricity_cost(x1, &s_hi);
        assert!(b_hi.total_vnd + 1e-6 >= b1.total_vnd);

        // Effective rate bounds
        if mode != "fixed" && x1 > 0.0 {
            let tiers = if mode == "evn-6-tier" {
                EVN_6_TIER_LEGACY
            } else {
                EVN_5_TIER_2026
            };
            let vat_mult = 1.0 + vat / 100.0;
            let min_r = tiers[0].price_vnd * vat_mult;
            let max_r = tiers[tiers.len() - 1].price_vnd * vat_mult;
            assert!(b1.effective_rate_vnd_per_kwh + 1e-6 >= min_r);
            assert!(b1.effective_rate_vnd_per_kwh - 1e-6 <= max_r);
        }

        // Exact budget inverse over wide range including >3000 kWh
        let target_vnd = rng.f64_range(0.0, 50_000_000.0);
        let solved = solve_monthly_kwh_for_vnd_budget(target_vnd, &s);
        assert!(solved.is_finite() && solved >= 0.0);
        let reconstructed = calculate_pc_electricity_cost(solved, &s).total_vnd;
        assert!(
            (reconstructed - target_vnd).abs() < 1e-2,
            "Inverse failed for mode={} target={} got={}",
            mode,
            target_vnd,
            reconstructed
        );
    }
}

#[test]
fn property_adaptive_budget_and_psu_curve_invariants() {
    let mut rng = Rng::new(0xB0D6_E700_2026_1227);

    for _ in 0..300 {
        let goal_vnd = rng.f64_range(1000.0, 5_000_000.0);
        let spent_before = rng.f64_range(0.0, 6_000_000.0);
        let start_day = ((rng.next_u64() % 28) + 1) as u32;
        let dom = ((rng.next_u64() % 28) + 1) as u32;

        let mut s = AppSettings::default();
        s.billing_start_day = start_day;
        s.budget.monthly_goal_type = "vnd".into();
        s.budget.monthly_goal_vnd = goal_vnd;
        s.budget.daily_cap_strategy = "adaptive".into();

        let today = NaiveDate::from_ymd_opt(2026, 12, dom).unwrap();
        let cycle = get_billing_cycle_for_date(today, start_day);
        let rem_days = (cycle.days_in_cycle.saturating_sub(cycle.days_elapsed) + 1).max(1) as f64;

        let prog = compute_budget_progress(10.0, spent_before, 0.0, 0.0, 0.0, &s, today);
        assert!(prog.daily_cap_vnd >= 0.0);
        let expected_total = goal_vnd.max(spent_before);
        assert!(
            ((spent_before + rem_days * prog.daily_cap_vnd) - expected_total).abs() < 1e-2,
            "Adaptive budget conservation failed"
        );

        let rated_eff = rng.f64_range(0.5, 1.0);
        let dc_watts = rng.f64_range(1.0, 1500.0);
        let psu_rated = rng.f64_range(250.0, 2000.0);
        let eff = compute_psu_efficiency_at_load(rated_eff, dc_watts, psu_rated);
        assert!(eff.is_finite() && (0.72..=0.96).contains(&eff));
        assert!(dc_watts / eff > dc_watts);
    }
}

#[test]
fn property_savings_decomposition_and_ewma_convex_hull() {
    let mut rng = Rng::new(0x5A7E_5000_2026_1227);
    let modes = ["freedom", "balanced", "eco", "ultra"];
    let plans = ["high", "balanced", "saver"];
    let hz_opts = [60u32, 75, 120, 144, 180, 240, 360];

    let mut profile = BaselineProfileState::default();
    let mut min_w = f64::INFINITY;
    let mut max_w = f64::NEG_INFINITY;
    for i in 0..50 {
        let w = rng.f64_range(30.0, 500.0);
        min_w = min_w.min(w);
        max_w = max_w.max(w);
        observe_baseline_sample(
            &mut profile,
            "desktop-light",
            Some("vscode"),
            TelemetryPoint {
                wall_watts: w,
                cpu_watts: w * 0.3,
                gpu_watts: w * 0.2,
                display_watts: 35.0,
                cpu_util_pct: 12.0,
                gpu_util_pct: 8.0,
                ts: 1000 + i * 1000,
            },
        );
    }
    let stats = profile.buckets.get("desktop-light").unwrap();
    assert!(stats.avg_wall_watts >= min_w - 1e-6 && stats.avg_wall_watts <= max_w + 1e-6);

    for _ in 0..300 {
        let wall_w = rng.f64_range(25.0, 800.0);
        let cpu_w = rng.f64_range(5.0, 250.0);
        let display_w = rng.f64_range(0.0, 120.0);
        let cpu_pct = rng.f64_range(0.0, 100.0);
        let gpu_pct = rng.f64_range(0.0, 100.0);
        let mode = modes[(rng.next_u64() as usize) % modes.len()];
        let plan = plans[(rng.next_u64() as usize) % plans.len()];
        let max_hz = hz_opts[(rng.next_u64() as usize) % hz_opts.len()];
        let cur_hz = if mode == "freedom" { max_hz } else { 60 };
        let mon_off = (rng.next_u64() & 1) == 1;
        let mitigated = [MitigatedAppDeltaInput {
            pre_watts: rng.f64_range(0.0, 60.0),
            live_watts: rng.f64_range(0.0, 10.0),
        }];

        let res = evaluate_tick_savings(&SavingsEvalInput {
            actual_wall_watts: wall_w,
            cpu_watts: cpu_w,
            display_watts: display_w,
            cpu_util_pct: cpu_pct,
            gpu_util_pct: gpu_pct,
            user_active: (rng.next_u64() & 1) == 1,
            foreground_app_key: None,
            psu_efficiency: 0.9,
            effective_mode: mode,
            active_power_plan: plan,
            current_refresh_hz: cur_hz,
            max_refresh_hz: max_hz,
            monitor_off_by_saver: mon_off,
            expected_monitor_on_watts: 48.0,
            mitigated_apps: &mitigated,
            profile: &profile,
        });

        assert!(res.saved_watts_total >= 0.0);
        assert!(res.mode_and_hz_watts >= 0.0);
        assert!(res.app_mitigation_watts >= 0.0);
        assert!(res.monitor_off_watts >= 0.0);
        let sum =
            ((res.monitor_off_watts + res.app_mitigation_watts + res.mode_and_hz_watts) * 10.0)
                .round()
                / 10.0;
        assert!((sum - res.saved_watts_total).abs() < 1e-9);
    }
}

#[test]
fn srum_millijoule_to_kwh_conversion_is_exact() {
    let now_str = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    // 3,600,000,000 mJ == 3,600,000 J == 1.0 kWh exactly
    let csv = format!(
        "AppId,TimeStamp,TotalEnergyConsumption,CPUEnergyConsumption,FaceTime,Foreground\n\
         C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe,{now_str},3600000000,1800000000,600,1\n"
    );
    let parsed = parse_srum_csv(&csv, 7);
    assert_eq!(parsed.records.len(), 1);
    assert!((parsed.records[0].energy_kwh - 1.0).abs() < 1e-12);
    assert!((parsed.records[0].cpu_energy_kwh - 0.5).abs() < 1e-12);
    assert!((parsed.records[0].active_sec - 600.0).abs() < 1e-9);
}

#[cfg(target_os = "windows")]
#[test]
fn thermal_msr_and_amd_smn_decoding_invariants() {
    use crate::thermal::{decode_amd_f17_cur_tmp, decode_intel_therm_status, decode_intel_tj_max};

    // Intel TjMax [23:16]: valid in [50, 130], rejected outside
    assert_eq!(decode_intel_tj_max(100u64 << 16), Some(100.0));
    assert_eq!(decode_intel_tj_max(49u64 << 16), None);
    assert_eq!(decode_intel_tj_max(131u64 << 16), None);

    // Intel Therm Status: bit 31 must be set when require_valid_bit=true; temp = TjMax - delta
    let valid_msr = 0x8000_0000u64 | (35u64 << 16);
    assert_eq!(decode_intel_therm_status(valid_msr, 100.0, true), Some(65.0));
    assert_eq!(decode_intel_therm_status(35u64 << 16, 100.0, true), None);

    // AMD F17h SMN: bits [31:21] * 0.125, minus 49 when bit 19 is set
    let raw_60c = (480u32) << 21; // 480 * 0.125 = 60.0 C
    assert_eq!(decode_amd_f17_cur_tmp(raw_60c), Some(60.0));
    let raw_offset = ((480u32) << 21) | 0x0008_0000; // 60 - 49 = 11.0 C
    assert_eq!(decode_amd_f17_cur_tmp(raw_offset), Some(11.0));
}

fn parse_sleep_state(s: &str) -> SleepState {
    match s {
        "S0ix" => SleepState::S0ix,
        "S4" => SleepState::S4,
        _ => SleepState::S3,
    }
}

#[test]
fn sleep_parity_vectors_and_randomized_properties() {
    let fixtures: ParityFixtures =
        serde_json::from_str(PARITY_VECTORS_JSON).expect("valid math-parity-vectors.json");

    for v in &fixtures.sleep_power_vectors {
        let out = resolve_sleep_wall_power(
            parse_sleep_state(&v.state),
            v.ac_online,
            &SleepPowerModelInput {
                enabled: v.enabled,
                is_laptop: v.is_laptop,
                custom_pc_sleep_watts: v.custom_pc_sleep_watts,
                calibrated_pc_sleep_watts: v.calibrated_pc_sleep_watts,
                external_monitor_count: v.external_monitor_count,
                external_monitor_standby_watts: v.external_monitor_standby_watts,
            },
        );
        assert!(
            (out.pc_watts - v.expected_pc_watts).abs() < 1e-6,
            "sleep pc_watts mismatch on {}",
            v.name
        );
        assert!(
            (out.display_watts - v.expected_display_watts).abs() < 1e-6,
            "sleep display_watts mismatch on {}",
            v.name
        );
        assert!(
            (out.total_watts - v.expected_total_watts).abs() < 1e-6,
            "sleep total_watts mismatch on {}",
            v.name
        );
    }

    for v in &fixtures.laptop_sleep_vectors {
        let kwh = compute_laptop_sleep_wall_kwh(&LaptopSleepEnergyInput {
            ac_start: v.ac_start,
            ac_end: v.ac_end,
            batt_start_wh: v.batt_start_wh,
            batt_end_wh: v.batt_end_wh,
            standby_wall_watts: v.standby_wall_watts,
            dt_sec: v.dt_sec,
            charger_efficiency: v.charger_efficiency,
        });
        assert!(
            (kwh - v.expected_kwh).abs() < 1e-6,
            "laptop sleep kwh mismatch on {}: got {kwh}, expected {}",
            v.name,
            v.expected_kwh
        );
    }

    for v in &fixtures.smart_plug_sleep_vectors {
        let kind = if v.counter_kind == "daily" {
            PlugCounterKind::DailyResetKwh
        } else {
            PlugCounterKind::LifetimeKwh
        };
        let out = reconcile_smart_plug_sleep_gap(&SmartPlugSleepGapInput {
            counter_kind: kind,
            c0_kwh: v.c0_kwh,
            c1_kwh: v.c1_kwh,
            same_local_day: v.same_local_day,
            same_local_month: v.same_local_month,
            month0_kwh: v.month0_kwh,
            month1_kwh: v.month1_kwh,
            dt_sec: v.dt_sec,
            dt_post_midnight_sec: v.dt_post_midnight_sec,
            other_strip_watts: v.other_strip_watts,
            model_total_sleep_watts: v.model_total_sleep_watts,
            ext_display_standby_watts: v.ext_display_standby_watts,
            is_laptop: v.is_laptop,
            sleep_state: parse_sleep_state(&v.sleep_state),
            prev_calibrated_pc_watts: v.prev_calibrated_pc_watts,
        });
        assert_eq!(out.used_plug_counter, v.expected_used_plug, "{}", v.name);
        assert!(
            (out.sleep_kwh - v.expected_sleep_kwh).abs() < 1e-6,
            "plug sleep_kwh mismatch on {}",
            v.name
        );
        assert_eq!(
            out.updated_calibrated_pc_watts, v.expected_calibrated_pc_watts,
            "{}",
            v.name
        );
    }

    // Randomized property invariants across 300 trials
    let mut rng = Rng::new(0x51EE_900D_CAFE_BABE);
    for _ in 0..300 {
        let live_sec = rng.f64_range(0.0, 3600.0);
        let ev_on = rng.f64_range(0.0, 3600.0);
        let ev_slp = rng.f64_range(0.0, 3600.0);
        let ev_slp_kwh = rng.f64_range(0.0, 0.05);
        let p1 = reconcile_hour_bucket_sleep_and_active(
            live_sec, 0.0, 0.0, 0.0, ev_on, ev_slp, ev_slp_kwh,
        );
        assert!(live_sec + p1.next_bf_sec + p1.next_sleep_sec <= 3600.0 + 1e-6);

        let p2 = reconcile_hour_bucket_sleep_and_active(
            live_sec,
            p1.next_bf_sec,
            p1.next_sleep_sec,
            p1.next_sleep_kwh,
            ev_on,
            ev_slp,
            ev_slp_kwh,
        );
        assert_eq!(p2.delta_sleep_sec, 0.0);
        assert_eq!(p2.delta_sleep_kwh, 0.0);
        assert_eq!(p2.delta_bf_sec, 0.0);

        let disp_w = rng.f64_range(0.0, 3.0);
        let pc_w = rng.f64_range(0.5, 25.0);
        let split = split_sleep_category_kwh(p1.delta_sleep_kwh, disp_w, disp_w + pc_w);
        assert_eq!(split.compute, 0.0);
        assert_eq!(split.peripheral, 0.0);
        assert!((split.display + split.system - p1.delta_sleep_kwh).abs() < 1e-12);

        // Live encroachment preserves simplex & sleep isolation
        let dt = rng.f64_range(0.2, 5.0);
        let enc = compute_live_tick_encroachment(
            live_sec,
            p1.next_bf_sec,
            p1.next_sleep_sec,
            p1.next_sleep_kwh,
            dt,
        );
        assert!(enc.next_live_sec + enc.next_bf_sec + enc.next_sleep_sec <= 3600.0 + 1e-6);
        if p1.next_sleep_sec <= (3600.0 - enc.next_live_sec).max(0.0) {
            assert!((enc.next_sleep_sec - p1.next_sleep_sec).abs() < 1e-9);
            assert_eq!(enc.sleep_energy_trim_kwh, 0.0);
        }

        // Anti-explosion active wattage recovery
        let act_w = rng.f64_range(20.0, 400.0);
        let act_sec = rng.f64_range(10.0, 3600.0);
        let act_kwh = (act_w * act_sec) / 3_600_000.0;
        let slp_kwh = rng.f64_range(0.0, 0.2);
        let rec_w = active_avg_watts(act_kwh + slp_kwh, Some(slp_kwh), act_sec).unwrap();
        assert!((rec_w - act_w).abs() < 1e-6);

        // Smart plug safety envelope
        let is_laptop = (rng.next_u64() & 1) == 1;
        let state = if (rng.next_u64() & 1) == 1 {
            SleepState::S0ix
        } else {
            SleepState::S3
        };
        let (p_min, p_max) = smart_plug_sleep_sanity_bounds(state, is_laptop, 0.5);
        let out = reconcile_smart_plug_sleep_gap(&SmartPlugSleepGapInput {
            counter_kind: PlugCounterKind::LifetimeKwh,
            c0_kwh: rng.f64_range(0.0, 500.0),
            c1_kwh: rng.f64_range(0.0, 500.0),
            same_local_day: true,
            same_local_month: true,
            month0_kwh: None,
            month1_kwh: None,
            dt_sec: rng.f64_range(60.0, 86_400.0),
            dt_post_midnight_sec: 1800.0,
            other_strip_watts: rng.f64_range(0.0, 40.0),
            model_total_sleep_watts: rng.f64_range(0.5, 12.0),
            ext_display_standby_watts: 0.5,
            is_laptop,
            sleep_state: state,
            prev_calibrated_pc_watts: None,
        });
        assert!(out.effective_wall_watts >= p_min - 1e-9);
        assert!(out.effective_wall_watts <= p_max + 1e-9);
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IdleScheduleVector {
    name: String,
    schedules: Vec<crate::types::KeepAwakeSchedule>,
    one_shot_until_ms: Option<i64>,
    one_shot_label: Option<String>,
    now_ms: i64,
    weekday_iso: u8,
    sec_of_day: u32,
    check_single_schedule: bool,
    expected_single_schedule_remaining_sec: Option<u64>,
    expected_active: bool,
    expected_active_until_ms: Option<i64>,
    expected_remaining_sec: u64,
    expected_matched_schedule_names: Vec<String>,
    expected_oneshot_active: bool,
    expected_oneshot_label: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IdleTimelineVector {
    name: String,
    profile: crate::types::StageProfileConfig,
    sleep_to_shutdown_supported: bool,
    expected_monitor_off_at_min: Option<u32>,
    expected_sleep_at_min: Option<u32>,
    expected_shutdown_at_min: Option<u32>,
    expected_relative_summary_vi: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IdleKeepAwakeWindowVec {
    active: bool,
    active_until_ms: Option<i64>,
    remaining_sec: u64,
    matched_schedule_names: Vec<String>,
    oneshot_active: bool,
    oneshot_label: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IdleSafetyDominanceVector {
    name: String,
    profile: crate::types::StageProfileConfig,
    keep_awake_window: IdleKeepAwakeWindowVec,
    keep_awake_apps: Vec<crate::types::KeepAwakeAppRule>,
    media_activity: Vec<crate::types::AppMediaActivitySample>,
    presentation_mode_active: bool,
    foreground_app_key: String,
    apps: Vec<crate::types::AppLiveMetric>,
    gpu_video_encode_pct: f64,
    protect_unsaved_work: bool,
    block_on_ambiguous_workload: bool,
    unsaved_work_app_keys: Vec<String>,
    ambiguous_workload_active: bool,
    ambiguous_workload_label: Option<String>,
    ambiguous_workload_keys: Vec<String>,
    manual_monitor_off_latched: bool,
    sleep_to_shutdown_capability: crate::types::SleepToShutdownCapability,
    expected_allow_monitor_off: bool,
    expected_allow_sleep: bool,
    expected_allow_shutdown: bool,
    expected_freeze_blocked_app_keys: Vec<String>,
    expected_display_blocker_kinds: Vec<String>,
    expected_system_blocker_kinds: Vec<String>,
}

#[test]
fn idle_policy_parity_vectors_and_randomized_properties() {
    use crate::idle_policy::{
        clamp_stage_minutes, compute_derived_timeline, evaluate_keep_awake_union,
        evaluate_safety_dominance, is_schedule_active_at, KeepAwakeWindowEval,
        SafetyDominanceInput, AUDIO_PEAK_THRESHOLD, VIDEO_DECODE_THRESHOLD_PCT,
    };
    use crate::types::{
        AppLiveMetric, AppMediaActivitySample, KeepAwakeAppRule, KeepAwakeSchedule,
        SleepToShutdownCapability, StageProfileConfig,
    };

    let fixtures: ParityFixtures =
        serde_json::from_str(PARITY_VECTORS_JSON).expect("valid math-parity-vectors.json");

    for v in &fixtures.idle_schedule_vectors {
        if v.check_single_schedule && v.schedules.len() == 1 {
            let single = is_schedule_active_at(&v.schedules[0], v.weekday_iso, v.sec_of_day);
            assert_eq!(
                single, v.expected_single_schedule_remaining_sec,
                "single schedule mismatch on {}",
                v.name
            );
        }
        let eval = evaluate_keep_awake_union(
            &v.schedules,
            v.one_shot_until_ms,
            v.one_shot_label.as_deref(),
            v.now_ms,
            v.weekday_iso,
            v.sec_of_day,
        );
        assert_eq!(eval.active, v.expected_active, "{}", v.name);
        assert_eq!(eval.active_until_ms, v.expected_active_until_ms, "{}", v.name);
        assert_eq!(eval.remaining_sec, v.expected_remaining_sec, "{}", v.name);
        assert_eq!(
            eval.matched_schedule_names, v.expected_matched_schedule_names,
            "{}",
            v.name
        );
        assert_eq!(eval.oneshot_active, v.expected_oneshot_active, "{}", v.name);
        assert_eq!(eval.oneshot_label, v.expected_oneshot_label, "{}", v.name);
    }

    for v in &fixtures.idle_timeline_vectors {
        let out = compute_derived_timeline(&v.profile, v.sleep_to_shutdown_supported);
        assert_eq!(out.monitor_off_at_min, v.expected_monitor_off_at_min, "{}", v.name);
        assert_eq!(out.sleep_at_min, v.expected_sleep_at_min, "{}", v.name);
        assert_eq!(out.shutdown_at_min, v.expected_shutdown_at_min, "{}", v.name);
        assert_eq!(out.relative_summary_vi, v.expected_relative_summary_vi, "{}", v.name);
    }

    for v in &fixtures.idle_safety_dominance_vectors {
        let kw = KeepAwakeWindowEval {
            active: v.keep_awake_window.active,
            active_until_ms: v.keep_awake_window.active_until_ms,
            remaining_sec: v.keep_awake_window.remaining_sec,
            matched_schedule_names: v.keep_awake_window.matched_schedule_names.clone(),
            oneshot_active: v.keep_awake_window.oneshot_active,
            oneshot_label: v.keep_awake_window.oneshot_label.clone(),
        };
        let out = evaluate_safety_dominance(&SafetyDominanceInput {
            profile: &v.profile,
            keep_awake_window: &kw,
            keep_awake_apps: &v.keep_awake_apps,
            media_activity: &v.media_activity,
            presentation_mode_active: v.presentation_mode_active,
            foreground_app_key: &v.foreground_app_key,
            apps: &v.apps,
            gpu_video_encode_pct: v.gpu_video_encode_pct,
            protect_unsaved_work: v.protect_unsaved_work,
            block_on_ambiguous_workload: v.block_on_ambiguous_workload,
            unsaved_work_app_keys: &v.unsaved_work_app_keys,
            ambiguous_workload_active: v.ambiguous_workload_active,
            ambiguous_workload_label: v.ambiguous_workload_label.as_deref(),
            ambiguous_workload_keys: &v.ambiguous_workload_keys,
            manual_monitor_off_latched: v.manual_monitor_off_latched,
            sleep_to_shutdown_capability: &v.sleep_to_shutdown_capability,
        });
        assert_eq!(out.allow_monitor_off, v.expected_allow_monitor_off, "{}", v.name);
        assert_eq!(out.allow_sleep, v.expected_allow_sleep, "{}", v.name);
        assert_eq!(out.allow_shutdown, v.expected_allow_shutdown, "{}", v.name);
        assert_eq!(
            out.freeze_blocked_app_keys, v.expected_freeze_blocked_app_keys,
            "{}",
            v.name
        );
        let disp_kinds: Vec<String> = out.display_blockers.iter().map(|b| b.kind.clone()).collect();
        let sys_kinds: Vec<String> = out.system_blockers.iter().map(|b| b.kind.clone()).collect();
        assert_eq!(disp_kinds, v.expected_display_blocker_kinds, "{}", v.name);
        assert_eq!(sys_kinds, v.expected_system_blocker_kinds, "{}", v.name);
    }

    // 300 deterministic randomized trials verifying schedule partitioning, union bounds,
    // derived timeline monotonicity, and multi-app safety dominance + video_decode_attributed isolation
    let mut rng = Rng::new(0x1D1E_9011_2026_1228);
    let fmt_hhmm = |total_min: u32| -> String {
        format!("{:02}:{:02}", total_min / 60, total_min % 60)
    };

    for i in 0..300u32 {
        // 1. Schedule bounds, daytime gap exclusion, and union dominance
        let s1_min = (rng.next_u64() % 1440) as u32;
        let e1_min = (rng.next_u64() % 1440) as u32;
        let s2_min = (rng.next_u64() % 1440) as u32;
        let e2_min = (rng.next_u64() % 1440) as u32;
        let mask1 = ((rng.next_u64() % 127) + 1) as u8;
        let mask2 = ((rng.next_u64() % 127) + 1) as u8;
        let mut days1 = Vec::new();
        let mut days2 = Vec::new();
        for d in 1u8..=7 {
            if (mask1 & (1 << (d - 1))) != 0 {
                days1.push(d);
            }
            if (mask2 & (1 << (d - 1))) != 0 {
                days2.push(d);
            }
        }
        let wd = ((rng.next_u64() % 7) + 1) as u8;
        let sec = (rng.next_u64() % 86_400) as u32;

        let sched1 = KeepAwakeSchedule {
            id: format!("s1-{i}"),
            name: "Ca 1".into(),
            enabled: true,
            start_time: fmt_hhmm(s1_min),
            end_time: fmt_hhmm(e1_min),
            days_of_week: days1,
        };
        let sched2 = KeepAwakeSchedule {
            id: format!("s2-{i}"),
            name: "Ca 2".into(),
            enabled: (rng.next_u64() & 1) == 1,
            start_time: fmt_hhmm(s2_min),
            end_time: fmt_hhmm(e2_min),
            days_of_week: days2,
        };

        let r1 = is_schedule_active_at(&sched1, wd, sec);
        if s1_min == e1_min {
            assert_eq!(r1, None);
        } else if s1_min > e1_min && sec >= e1_min * 60 && sec < s1_min * 60 {
            assert_eq!(r1, None);
        }
        if let Some(rem) = r1 {
            assert!((1..=86_400).contains(&rem));
        }

        let single_union =
            evaluate_keep_awake_union(std::slice::from_ref(&sched1), None, None, 1_700_000_000_000, wd, sec);
        assert_eq!(single_union.active, r1.is_some());
        assert_eq!(single_union.remaining_sec, r1.unwrap_or(0));

        let oneshot_sec = if (rng.next_u64() & 1) == 1 {
            ((rng.next_u64() % 7200) + 1) as u64
        } else {
            0
        };
        let now_ms = 1_700_000_000_000_i64;
        let oneshot_until = if oneshot_sec > 0 {
            Some(now_ms + (oneshot_sec as i64) * 1000)
        } else {
            None
        };
        let r2 = is_schedule_active_at(&sched2, wd, sec);
        let max_ind = oneshot_sec.max(r1.unwrap_or(0)).max(r2.unwrap_or(0));
        let full_union = evaluate_keep_awake_union(
            &[sched1, sched2],
            oneshot_until,
            Some("Giữ sáng nhanh"),
            now_ms,
            wd,
            sec,
        );
        if max_ind > 0 {
            assert!(full_union.active);
            assert!(full_union.remaining_sec >= max_ind);
        } else {
            assert!(!full_union.active);
            assert_eq!(full_union.remaining_sec, 0);
        }

        // 2. Derived timeline strict monotonicity & capability suppression
        let p_cfg = StageProfileConfig {
            monitor_off_enabled: (rng.next_u64() & 1) == 1,
            monitor_off_min: (rng.next_u64() % 2000) as u32,
            sleep_enabled: (rng.next_u64() & 1) == 1,
            sleep_after_min: (rng.next_u64() % 2000) as u32,
            shutdown_enabled: (rng.next_u64() & 1) == 1,
            shutdown_after_min: (rng.next_u64() % 2000) as u32,
        };
        let cap_sup = (rng.next_u64() & 1) == 1;
        let tl = compute_derived_timeline(&p_cfg, cap_sup);
        for m in [tl.monitor_off_at_min, tl.sleep_at_min, tl.shutdown_at_min]
            .into_iter()
            .flatten()
        {
            assert!((1..=4320).contains(&m));
        }
        if let Some(m) = tl.monitor_off_at_min {
            assert_eq!(m, clamp_stage_minutes(p_cfg.monitor_off_min));
        }
        if let (Some(m), Some(s)) = (tl.monitor_off_at_min, tl.sleep_at_min) {
            assert!(s > m);
        }
        if let (Some(s), Some(d)) = (tl.sleep_at_min, tl.shutdown_at_min) {
            assert!(d > s);
        }
        if let (Some(m), Some(d)) = (tl.monitor_off_at_min, tl.shutdown_at_min) {
            assert!(d > m);
        }
        if p_cfg.sleep_enabled && p_cfg.shutdown_enabled && !cap_sup {
            assert_eq!(tl.shutdown_at_min, None);
        }

        // 3. Multi-app safety dominance lattice & per-PID video_decode_attributed isolation
        let bits = rng.next_u64();
        let manual_off = (bits & 1) != 0;
        let sched_active = (bits & 2) != 0;
        let win_visible = (bits & 4) != 0;
        let audio_muted = (bits & 8) != 0;
        let gsmtc_playing = (bits & 16) != 0;
        let video_attributed = (bits & 32) != 0;
        let has_blender = (bits & 64) != 0;
        let has_vscode = (bits & 128) != 0;
        let protect_unsaved = (bits & 256) != 0;
        let slp_and_shd = (bits & 512) != 0;
        let gsmtc_is_video = (bits & 1024) != 0;
        let shell_presentation = (bits & 2048) != 0;
        let block_on_ambiguous_workload = (bits & 4096) != 0;
        let low_load_key = match (bits >> 13) % 3 {
            0 => None,
            1 => Some("python"),
            _ => Some("ffmpeg"),
        };

        let audio_peak = rng.f64_range(0.0, 0.8) as f32;
        let video_decode_pct = rng.f64_range(0.0, 40.0);

        let rule = KeepAwakeAppRule {
            app_key: "operagx".into(),
            name: "Opera GX".into(),
            exe_hint: "opera.exe".into(),
            enabled: true,
            allow_audio: true,
            allow_video: true,
            allow_presentation: true,
        };
        let sample = AppMediaActivitySample {
            app_key: "operagx".into(),
            name: "Opera GX".into(),
            audio_active: audio_peak > 0.0,
            audio_peak,
            audio_muted,
            gsmtc_playing,
            gsmtc_is_video,
            window_visible: win_visible,
            is_presentation_window: false,
            video_decode_pct,
            video_decode_attributed: video_attributed,
        };
        let unrelated_vlc = AppMediaActivitySample {
            app_key: "vlc".into(),
            name: "VLC".into(),
            audio_active: false,
            audio_peak: 0.0,
            audio_muted: true,
            gsmtc_playing: true,
            gsmtc_is_video: true,
            window_visible: true,
            is_presentation_window: false,
            video_decode_pct: 35.0,
            video_decode_attributed: true,
        };

        let mut apps = vec![AppLiveMetric {
            app_key: "valorant".into(),
            name: "VALORANT".into(),
            exe_name: "VALORANT.exe".into(),
            watts: 35.0,
            cpu_watts: 15.0,
            gpu_watts: 20.0,
            cpu_pct: 20.0,
            gpu_pct: 25.0,
            ram_mb: 3000.0,
            is_foreground: true,
            window_title: "VALORANT".into(),
            category: Some("game".into()),
            ..Default::default()
        }];
        if has_blender {
            apps.push(AppLiveMetric {
                app_key: "blender".into(),
                name: "Blender".into(),
                exe_name: "blender.exe".into(),
                watts: 90.0,
                cpu_watts: 40.0,
                gpu_watts: 50.0,
                cpu_pct: 55.0,
                gpu_pct: 70.0,
                ram_mb: 6000.0,
                is_foreground: false,
                window_title: "Blender".into(),
                category: Some("creative".into()),
                ..Default::default()
            });
        }
        if has_vscode {
            apps.push(AppLiveMetric {
                app_key: "vscode".into(),
                name: "VS Code".into(),
                exe_name: "Code.exe".into(),
                watts: 2.0,
                cpu_watts: 1.5,
                gpu_watts: 0.5,
                cpu_pct: 1.0,
                gpu_pct: 0.0,
                ram_mb: 900.0,
                is_foreground: false,
                window_title: "VS Code".into(),
                category: Some("dev".into()),
                ..Default::default()
            });
        }

        if let Some(key) = low_load_key {
            apps.push(AppLiveMetric {
                app_key: key.into(), name: key.into(), ram_mb: 30.0, category: Some("dev".into()),
                ..Default::default()
            });
        }

        let safety_profile = StageProfileConfig {
            monitor_off_enabled: true,
            monitor_off_min: 10,
            sleep_enabled: slp_and_shd,
            sleep_after_min: 20,
            shutdown_enabled: slp_and_shd,
            shutdown_after_min: 30,
        };
        let kw_eval = KeepAwakeWindowEval {
            active: sched_active,
            active_until_ms: sched_active.then_some(now_ms + 3_600_000),
            remaining_sec: if sched_active { 3600 } else { 0 },
            matched_schedule_names: if sched_active {
                vec!["Học tối".into()]
            } else {
                Vec::new()
            },
            oneshot_active: false,
            oneshot_label: None,
        };
        let cap = SleepToShutdownCapability {
            supported: cap_sup,
            code: if cap_sup {
                "supported_s3_rtc".into()
            } else {
                "unsupported_no_wake_scheduler".into()
            },
            reason_vi: "Test".into(),
        };

        let safety = evaluate_safety_dominance(&SafetyDominanceInput {
            profile: &safety_profile,
            keep_awake_window: &kw_eval,
            keep_awake_apps: &[rule],
            media_activity: &[sample, unrelated_vlc],
            presentation_mode_active: shell_presentation,
            foreground_app_key: "operagx",
            apps: &apps,
            gpu_video_encode_pct: 0.0,
            protect_unsaved_work: protect_unsaved,
            block_on_ambiguous_workload,
            unsaved_work_app_keys: &[],
            ambiguous_workload_active: false,
            ambiguous_workload_label: None,
            ambiguous_workload_keys: &[],
            manual_monitor_off_latched: manual_off,
            sleep_to_shutdown_capability: &cap,
        });

        let expected_audio_block = !audio_muted && audio_peak > AUDIO_PEAK_THRESHOLD;
        let expected_video_block = win_visible
            && ((gsmtc_playing && gsmtc_is_video)
                || (video_attributed && video_decode_pct >= VIDEO_DECODE_THRESHOLD_PCT));
        let expected_display_block = sched_active || expected_audio_block || expected_video_block;
        let expected_workload_block = has_blender || low_load_key == Some("ffmpeg")
            || (low_load_key == Some("python") && block_on_ambiguous_workload);

        assert_eq!(safety.allow_monitor_off, manual_off || !expected_display_block);
        assert_eq!(safety.allow_sleep, !expected_workload_block);
        let unsaved_eff = protect_unsaved && (has_blender || has_vscode);
        let cap_block = slp_and_shd && !cap_sup;
        assert_eq!(safety.allow_shutdown, !expected_workload_block && !unsaved_eff && !cap_block);
        if let Some(key) = low_load_key {
            assert!(safety.freeze_blocked_app_keys.iter().any(|blocked| blocked == key));
        }
        if has_blender {
            assert!(safety.freeze_blocked_app_keys.contains(&"blender".to_string()));
        }
    }
}

#[test]
fn game_activity_hysteresis_and_pid_lifetime_properties() {
    use crate::idle_policy::IdlePolicyEngine;
    use crate::types::{
        AppLiveMetric, AppStageOverride, ForegroundProcessActivity, PowerAutomationSettings,
        RawSensorTick, StageProfileConfig,
    };

    let mut rng = Rng::new(0x6A3E_D159_2027_0102);
    let eco = PowerAutomationSettings {
        active_mode: "eco".into(),
        ..Default::default()
    };

    let mk_tick = |ts_ms: i64,
                   pid: u32,
                   creation: Option<u64>,
                   cpu_pct: Option<f64>,
                   gpu_3d_pct: Option<f64>| {
        RawSensorTick {
            ts: ts_ms,
            idle_sec: (ts_ms as f64) / 1000.0,
            foreground_app_key: "honkai-star-rail".into(),
            foreground_process_activity: Some(ForegroundProcessActivity {
                pid,
                pid_creation_filetime: creation,
                cpu_pct,
                gpu_3d_pct,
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
    };

    // 1. Cold randomized trials: if either signal is missing, out of range, or < 3.0%, never enters.
    for _ in 0..200u32 {
        let cpu_ok = (rng.next_u64() % 2) == 0;
        let gpu_ok = (rng.next_u64() % 2) == 0;
        let ct_known = (rng.next_u64() % 4) != 0;
        let cpu = cpu_ok.then_some(((rng.next_u64() % 1100) as f64) / 10.0);
        let gpu = gpu_ok.then_some(((rng.next_u64() % 1100) as f64) / 10.0);
        let ct = ct_known.then_some(100_000 + rng.next_u64() % 5);
        let raw = mk_tick(100_000, 3808, ct, cpu, gpu);
        let mut engine = IdlePolicyEngine::new();
        let out = engine.tick_at_local_time(&raw, &eco, raw.ts, 1, 100);
        let expected = ct.is_some()
            && cpu.is_some_and(|v| (3.0..=100.0).contains(&v))
            && gpu.is_some_and(|v| (3.0..=100.0).contains(&v));
        assert_eq!(out.keep_awake_required, expected);
    }

    // 2. Grace boundary: 11_999ms stays protected; 12_000ms expires when signals are absent.
    {
        let mut engine = IdlePolicyEngine::new();
        let active = mk_tick(100_000, 3808, Some(500), Some(6.2), Some(5.14));
        assert!(engine.tick_at_local_time(&active, &eco, active.ts, 1, 100).keep_awake_required);
        let still_grace = mk_tick(111_999, 3808, Some(500), None, None);
        assert!(engine.tick_at_local_time(&still_grace, &eco, still_grace.ts, 1, 111).keep_awake_required);
        let expired = mk_tick(112_000, 3808, Some(500), None, None);
        assert!(!engine.tick_at_local_time(&expired, &eco, expired.ts, 1, 112).keep_awake_required);
    }

    // 3. Lifetime mismatch & unknown creation time drop grace even inside 12s.
    {
        let mut engine = IdlePolicyEngine::new();
        let active = mk_tick(100_000, 3808, Some(500), Some(6.2), Some(5.14));
        assert!(engine.tick_at_local_time(&active, &eco, active.ts, 1, 100).keep_awake_required);
        let mismatch = mk_tick(102_000, 3808, Some(501), Some(0.1), Some(0.1));
        assert!(!engine.tick_at_local_time(&mismatch, &eco, mismatch.ts, 1, 102).keep_awake_required);

        let mut engine2 = IdlePolicyEngine::new();
        assert!(engine2.tick_at_local_time(&active, &eco, active.ts, 1, 100).keep_awake_required);
        let unknown_ct = mk_tick(102_000, 3808, None, Some(6.2), Some(5.14));
        assert!(!engine2.tick_at_local_time(&unknown_ct, &eco, unknown_ct.ts, 1, 102).keep_awake_required);
    }

    // 4. Unrelated background override never suppresses; explicit foreground override always does.
    {
        let mut policy = eco.clone();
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
        let mut raw = mk_tick(420_000, 3808, Some(500), Some(6.2), Some(5.14));
        raw.apps.push(AppLiveMetric {
            app_key: "discord".into(),
            name: "Discord".into(),
            exe_name: "Discord.exe".into(),
            is_foreground: false,
            ..Default::default()
        });
        let mut engine = IdlePolicyEngine::new();
        assert!(engine.tick_at_local_time(&raw, &policy, raw.ts, 1, 420).keep_awake_required);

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
        let mut engine_fg = IdlePolicyEngine::new();
        assert!(!engine_fg.tick_at_local_time(&raw, &policy, raw.ts, 1, 420).keep_awake_required);
    }
}

use chrono::{Datelike, Local, NaiveDate};
use crate::types::{AppSettings, BudgetProgressSummary};

#[derive(Debug, Clone)]
pub struct TariffTier {
    pub label: &'static str,
    pub up_to_kwh: Option<f64>,
    pub price_vnd: f64,
}

pub const EVN_5_TIER_2026: &[TariffTier] = &[
    TariffTier { label: "Bậc 1 (0 – 100 kWh)", up_to_kwh: Some(100.0), price_vnd: 1901.0 },
    TariffTier { label: "Bậc 2 (101 – 200 kWh)", up_to_kwh: Some(200.0), price_vnd: 2289.0 },
    TariffTier { label: "Bậc 3 (201 – 400 kWh)", up_to_kwh: Some(400.0), price_vnd: 2894.0 },
    TariffTier { label: "Bậc 4 (401 – 700 kWh)", up_to_kwh: Some(700.0), price_vnd: 3456.0 },
    TariffTier { label: "Bậc 5 (701 kWh trở lên)", up_to_kwh: None, price_vnd: 3844.0 },
];

pub const EVN_6_TIER_LEGACY: &[TariffTier] = &[
    TariffTier { label: "Bậc 1 (0 – 50 kWh)", up_to_kwh: Some(50.0), price_vnd: 1984.0 },
    TariffTier { label: "Bậc 2 (51 – 100 kWh)", up_to_kwh: Some(100.0), price_vnd: 2050.0 },
    TariffTier { label: "Bậc 3 (101 – 200 kWh)", up_to_kwh: Some(200.0), price_vnd: 2380.0 },
    TariffTier { label: "Bậc 4 (201 – 300 kWh)", up_to_kwh: Some(300.0), price_vnd: 2998.0 },
    TariffTier { label: "Bậc 5 (301 – 400 kWh)", up_to_kwh: Some(400.0), price_vnd: 3350.0 },
    TariffTier { label: "Bậc 6 (401 kWh trở lên)", up_to_kwh: None, price_vnd: 3460.0 },
];

pub fn get_tiers_for_mode(mode: &str) -> &'static [TariffTier] {
    if mode == "evn-6-tier" {
        EVN_6_TIER_LEGACY
    } else {
        EVN_5_TIER_2026
    }
}

pub fn days_in_month(year: i32, month1: u32) -> u32 {
    let (ny, nm) = if month1 == 12 { (year + 1, 1) } else { (year, month1 + 1) };
    let first_this = NaiveDate::from_ymd_opt(year, month1, 1).unwrap();
    let first_next = NaiveDate::from_ymd_opt(ny, nm, 1).unwrap();
    (first_next - first_this).num_days() as u32
}

#[derive(Debug, Clone)]
pub struct BillingCycleRange {
    pub start_date_key: String,
    pub end_date_key: String,
    pub short_label: String,
    pub range_label: String,
    pub days_in_cycle: u32,
    pub days_elapsed: u32,
}

pub fn get_billing_cycle_for_date(today: NaiveDate, billing_start_day: u32) -> BillingCycleRange {
    let start_day = billing_start_day.clamp(1, 28);
    let y = today.year();
    let m = today.month();
    let d = today.day();

    let (start_date, next_reset) = if d >= start_day {
        let s = NaiveDate::from_ymd_opt(y, m, start_day).unwrap();
        let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
        let nr = NaiveDate::from_ymd_opt(ny, nm, start_day).unwrap();
        (s, nr)
    } else {
        let (py, pm) = if m == 1 { (y - 1, 12) } else { (y, m - 1) };
        let s = NaiveDate::from_ymd_opt(py, pm, start_day).unwrap();
        let nr = NaiveDate::from_ymd_opt(y, m, start_day).unwrap();
        (s, nr)
    };

    let end_date = next_reset.pred_opt().unwrap_or(start_date);
    let days_in_cycle = ((end_date - start_date).num_days() + 1).max(28) as u32;
    let days_elapsed = ((today - start_date).num_days() + 1).clamp(1, days_in_cycle as i64) as u32;

    BillingCycleRange {
        start_date_key: start_date.format("%Y-%m-%d").to_string(),
        end_date_key: end_date.format("%Y-%m-%d").to_string(),
        short_label: format!("Tháng {}", start_date.month()),
        range_label: format!("từ {:02}/{:02}", start_date.day(), start_date.month()),
        days_in_cycle,
        days_elapsed,
    }
}

pub fn get_current_billing_cycle(billing_start_day: u32) -> BillingCycleRange {
    let today = Local::now().date_naive();
    get_billing_cycle_for_date(today, billing_start_day)
}

#[derive(Debug, Clone)]
pub struct BillCalculation {
    pub total_vnd: f64,
    pub effective_rate_vnd_per_kwh: f64,
}

pub fn calculate_pc_electricity_cost(pc_kwh: f64, settings: &AppSettings) -> BillCalculation {
    let safe_kwh = pc_kwh.max(0.0);
    if settings.tariff_mode == "fixed" {
        let rate = settings.fixed_rate_vnd.max(0.0);
        return BillCalculation {
            total_vnd: safe_kwh * rate,
            effective_rate_vnd_per_kwh: rate,
        };
    }

    let tiers = get_tiers_for_mode(&settings.tariff_mode);
    let baseline = settings.household_baseline_kwh.max(0.0);
    let vat_mult = 1.0 + settings.vat_percent.max(0.0) / 100.0;

    let start = baseline;
    let end = baseline + safe_kwh;
    let mut prev_bound = 0.0_f64;
    let mut pre_vat = 0.0_f64;

    for tier in tiers {
        let upper = tier.up_to_kwh.unwrap_or(f64::INFINITY);
        let overlap_start = start.max(prev_bound);
        let overlap_end = end.min(upper);
        let slice = (overlap_end - overlap_start).max(0.0);
        if slice > 0.0 {
            pre_vat += slice * tier.price_vnd;
        }
        prev_bound = upper;
        if prev_bound >= end {
            break;
        }
    }

    let total_vnd = pre_vat * vat_mult;
    let fallback_tier = tiers
        .iter()
        .find(|t| t.up_to_kwh.map_or(true, |u| start < u))
        .unwrap_or(&tiers[tiers.len() - 1]);
    let effective_rate = if safe_kwh > 0.0 {
        total_vnd / safe_kwh
    } else {
        fallback_tier.price_vnd * vat_mult
    };

    BillCalculation {
        total_vnd,
        effective_rate_vnd_per_kwh: effective_rate,
    }
}

pub fn get_marginal_rate_vnd_per_kwh(month_pc_kwh: f64, settings: &AppSettings) -> f64 {
    if settings.tariff_mode == "fixed" {
        return settings.fixed_rate_vnd.max(0.0);
    }
    let tiers = get_tiers_for_mode(&settings.tariff_mode);
    let pos = settings.household_baseline_kwh.max(0.0) + month_pc_kwh.max(0.0);
    let vat_mult = 1.0 + settings.vat_percent.max(0.0) / 100.0;
    let active = tiers
        .iter()
        .find(|t| t.up_to_kwh.map_or(true, |u| pos < u))
        .unwrap_or(&tiers[tiers.len() - 1]);
    active.price_vnd * vat_mult
}

pub fn kwh_to_vnd(kwh: f64, rate: f64) -> f64 {
    kwh.max(0.0) * rate.max(0.0)
}

pub fn solve_monthly_kwh_for_vnd_budget(target_vnd: f64, settings: &AppSettings) -> f64 {
    let goal = target_vnd.max(0.0);
    if goal <= 0.0 {
        return 0.0;
    }
    if settings.tariff_mode == "fixed" {
        return goal / settings.fixed_rate_vnd.max(1.0);
    }
    let mut lo = 0.0_f64;
    let mut hi = 3000.0_f64;
    for _ in 0..32 {
        let mid = (lo + hi) * 0.5;
        let cost = calculate_pc_electricity_cost(mid, settings).total_vnd;
        if cost < goal {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo + hi) * 0.5
}

pub fn compute_budget_progress(
    month_spent_kwh: f64,
    month_spent_vnd: f64,
    today_spent_kwh: f64,
    today_spent_vnd: f64,
    today_active_sec: f64,
    settings: &AppSettings,
    today: NaiveDate,
) -> BudgetProgressSummary {
    let budget = &settings.budget;
    let cycle = get_billing_cycle_for_date(today, settings.billing_start_day);

    let (monthly_goal_vnd, monthly_goal_kwh) = if budget.monthly_goal_type == "kwh" {
        let kwh = budget.monthly_goal_kwh.max(1.0);
        let vnd = calculate_pc_electricity_cost(kwh, settings).total_vnd;
        (vnd, kwh)
    } else {
        let vnd = budget.monthly_goal_vnd.max(1000.0);
        let kwh = solve_monthly_kwh_for_vnd_budget(vnd, settings);
        (vnd, kwh)
    };

    let rem_days = (cycle.days_in_cycle.saturating_sub(cycle.days_elapsed) + 1).max(1) as f64;
    let spent_before_today_vnd = (month_spent_vnd - today_spent_vnd).max(0.0);
    let spent_before_today_kwh = (month_spent_kwh - today_spent_kwh).max(0.0);

    let (daily_cap_vnd, daily_cap_kwh) = if budget.daily_cap_strategy == "adaptive" {
        (
            (monthly_goal_vnd - spent_before_today_vnd).max(0.0) / rem_days,
            (monthly_goal_kwh - spent_before_today_kwh).max(0.0) / rem_days,
        )
    } else {
        (
            monthly_goal_vnd / cycle.days_in_cycle as f64,
            monthly_goal_kwh / cycle.days_in_cycle as f64,
        )
    };

    let month_pct = if monthly_goal_vnd > 0.0 {
        (month_spent_vnd / monthly_goal_vnd) * 100.0
    } else {
        0.0
    };
    let today_pct = if daily_cap_vnd > 1.0 {
        (today_spent_vnd / daily_cap_vnd) * 100.0
    } else if today_spent_vnd > 0.0 {
        100.0
    } else {
        0.0
    };

    let daily_time_cap_sec = budget.daily_time_cap_hours.max(0.5) * 3600.0;
    let today_time_pct = if budget.daily_time_cap_enabled {
        (today_active_sec / daily_time_cap_sec) * 100.0
    } else {
        0.0
    };

    let mut next_tier_label = None;
    let mut kwh_to_next_tier = None;
    let mut next_tier_rate_vnd = None;
    if settings.tariff_mode != "fixed" {
        let tiers = get_tiers_for_mode(&settings.tariff_mode);
        let total_pos = settings.household_baseline_kwh.max(0.0) + month_spent_kwh.max(0.0);
        let vat_mult = 1.0 + settings.vat_percent.max(0.0) / 100.0;
        if let Some((idx, tier)) = tiers
            .iter()
            .enumerate()
            .find(|(_, t)| t.up_to_kwh.map_or(true, |u| total_pos < u))
        {
            if let Some(upper) = tier.up_to_kwh {
                if idx + 1 < tiers.len() {
                    next_tier_label = Some(tiers[idx + 1].label.to_string());
                    kwh_to_next_tier = Some((upper - total_pos).max(0.0));
                    next_tier_rate_vnd = Some(tiers[idx + 1].price_vnd * vat_mult);
                }
            }
        }
    }

    let max_pct = today_pct
        .max(month_pct)
        .max(if budget.daily_time_cap_enabled { today_time_pct } else { 0.0 });
    let status = if max_pct >= 100.0 {
        "exceeded"
    } else if max_pct >= 80.0 {
        "warning"
    } else {
        "safe"
    };

    BudgetProgressSummary {
        enabled: budget.enabled,
        monthly_goal_vnd,
        monthly_goal_kwh,
        month_spent_vnd,
        month_spent_kwh,
        month_pct,
        daily_cap_vnd,
        daily_cap_kwh,
        today_spent_vnd,
        today_spent_kwh,
        today_pct,
        daily_time_cap_sec,
        today_active_sec,
        today_time_pct,
        status: status.into(),
        next_tier_label,
        kwh_to_next_tier,
        next_tier_rate_vnd,
    }
}

pub fn estimate_monthly_vnd_for_watts(
    watts: f64,
    daily_hours: f64,
    month_kwh_so_far: f64,
    settings: &AppSettings,
    days_in_mon: u32,
) -> f64 {
    let rate = get_marginal_rate_vnd_per_kwh(month_kwh_so_far, settings);
    ((watts.max(0.0) * daily_hours.max(1.0) * days_in_mon as f64) / 1000.0) * rate
}

/// Realistic load-dependent 80 Plus PSU efficiency curve (universal across any PC PSU).
pub fn compute_psu_efficiency_at_load(rated_eff: f64, dc_watts: f64, psu_rated_watts: f64) -> f64 {
    let peak = rated_eff.clamp(0.75, 0.96);
    let rated = psu_rated_watts.clamp(250.0, 2000.0);
    let load_ratio = (dc_watts.max(0.0) / rated).clamp(0.02, 1.1);

    let delta = if load_ratio < 0.10 {
        -0.06 + ((load_ratio - 0.02) / 0.08) * 0.035
    } else if load_ratio < 0.20 {
        -0.025 + ((load_ratio - 0.10) / 0.10) * 0.015
    } else if load_ratio <= 0.60 {
        -0.01 + (((load_ratio - 0.20) / 0.40) * std::f64::consts::PI).sin() * 0.01
    } else {
        -((load_ratio - 0.60) / 0.40) * 0.025
    };

    (peak + delta).clamp(0.72, 0.96)
}

/// Dynamic target refresh rate resolver for ANY monitor (60/75/100/120/144/165/180/240/360 Hz).
pub fn resolve_mode_target_hz(mode: &str, supported_rates: &[u32]) -> u32 {
    let mut clean: Vec<u32> = supported_rates
        .iter()
        .copied()
        .filter(|&r| r >= 48)
        .collect();
    clean.sort_unstable();
    clean.dedup();

    if clean.is_empty() {
        return match mode {
            "eco" | "ultra" => 60,
            "balanced" => 120,
            _ => 60,
        };
    }

    let max_hz = *clean.last().unwrap();
    let min_safe_hz = clean.iter().copied().find(|&r| r >= 59).unwrap_or(clean[0]);

    match mode {
        "freedom" => max_hz,
        "eco" | "ultra" => min_safe_hz,
        _ => {
            // Balanced: keep smooth mid step near 120Hz (< max_hz), or keep native max on <=75Hz displays
            if max_hz <= 75 {
                return max_hz;
            }
            let mid: Vec<u32> = clean
                .iter()
                .copied()
                .filter(|&r| r >= 90 && r <= 125 && r < max_hz)
                .collect();
            if !mid.is_empty() {
                return *mid
                    .iter()
                    .min_by_key(|&&r| (r as i32 - 120).abs())
                    .unwrap();
            }
            if let Some(&below) = clean.iter().rev().find(|&&r| r >= 75 && r < max_hz) {
                below
            } else {
                min_safe_hz
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evn_5_tier_marginal_bill_matches_ts_spec() {
        let mut s = AppSettings::default();
        s.tariff_mode = "evn-5-tier".into();
        s.vat_percent = 8.0;
        s.household_baseline_kwh = 150.0;
        // 50 kWh in Tier 2 (150..200 @ 2289) + 10 kWh in Tier 3 (200..210 @ 2894)
        let bill = calculate_pc_electricity_cost(60.0, &s);
        let expected = (50.0 * 2289.0 + 10.0 * 2894.0) * 1.08;
        assert!((bill.total_vnd - expected).abs() < 0.01);
    }

    #[test]
    fn dynamic_hz_works_for_any_monitor() {
        assert_eq!(resolve_mode_target_hz("freedom", &[60, 120, 144, 180]), 180);
        assert_eq!(resolve_mode_target_hz("balanced", &[60, 120, 144, 180]), 120);
        assert_eq!(resolve_mode_target_hz("eco", &[60, 120, 144, 180]), 60);
        assert_eq!(resolve_mode_target_hz("balanced", &[60, 100, 144]), 100);
        assert_eq!(resolve_mode_target_hz("balanced", &[60, 75]), 75);
        assert_eq!(resolve_mode_target_hz("freedom", &[60, 120, 240, 360]), 360);
        assert_eq!(resolve_mode_target_hz("balanced", &[60, 120, 240, 360]), 120);
    }

    #[test]
    fn psu_curve_dips_at_low_load_and_peaks_mid_load() {
        let idle = compute_psu_efficiency_at_load(0.90, 30.0, 650.0);
        let mid = compute_psu_efficiency_at_load(0.90, 280.0, 650.0);
        let full = compute_psu_efficiency_at_load(0.90, 620.0, 650.0);
        assert!(idle < mid);
        assert!((mid - 0.90).abs() < 0.015);
        assert!(full < mid);
    }
}

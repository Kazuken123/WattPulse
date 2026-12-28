//! Physically grounded PC & Laptop sleep/standby energy math module.
//!
//! Single source of truth (mirrored identically in `src/lib/sleepEnergy.ts` and
//! locked with Z3 SMT formal proofs + shared golden parity vectors):
//! - Models AC wall standby directly (S3 uses `+5VSB`, not the main 80+ ATX rail).
//! - Separates S3 Sleep (`EffectiveState=4`), S0ix Modern Standby (`506/507`),
//!   and S4 Hibernate (`EffectiveState=5`, 0 W AC).
//! - Prevents 200% laptop battery double-counting (on-battery sleep = 0 W AC;
//!   plugged-in sleep captures both standby draw and sleep-completed battery recharge).
//! - Enforces the 3-state hour-bucket simplex (`live_sec + backfilled_sec + sleep_sec <= 3600`)
//!   with trust dominance `Live Active > EventLog Sleep > Backfilled Active`, strict
//!   idempotence, and zero SRUM compute-pool leakage.
//! - Reconciles LAN Smart Plug cumulative kWh counters across sleep gaps with
//!   counter-reset protection, sanity gating, and EWMA auto-calibration.

use crate::types::CategoryWatts;

pub const DEFAULT_DESKTOP_S3_WATTS: f64 = 3.5;
pub const DEFAULT_DESKTOP_S0IX_WATTS: f64 = 6.5;
pub const DEFAULT_LAPTOP_AC_S3_WATTS: f64 = 1.2;
pub const DEFAULT_LAPTOP_AC_S0IX_WATTS: f64 = 2.2;

pub const DESKTOP_SLEEP_MIN_WATTS: f64 = 0.5;
pub const DESKTOP_SLEEP_MAX_WATTS: f64 = 25.0;
pub const LAPTOP_SLEEP_MIN_WATTS: f64 = 0.3;
pub const LAPTOP_SLEEP_MAX_WATTS: f64 = 10.0;

pub const DEFAULT_EXT_MONITOR_STANDBY_WATTS: f64 = 0.5;
pub const MAX_EXT_MONITOR_STANDBY_WATTS: f64 = 3.0;
pub const MAX_TOTAL_EXT_MONITOR_STANDBY_WATTS: f64 = 15.0;

pub const LAPTOP_CHARGER_EFFICIENCY: f64 = 0.88;
pub const SMART_PLUG_CALIBRATION_ALPHA: f64 = 0.20;
pub const SMART_PLUG_CALIBRATION_MIN_SEC: f64 = 1800.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SleepState {
    S3,
    S0ix,
    S4,
}

#[derive(Debug, Clone, Copy)]
pub struct SleepPowerModelInput {
    pub enabled: bool,
    pub is_laptop: bool,
    pub custom_pc_sleep_watts: Option<f64>,
    pub calibrated_pc_sleep_watts: Option<f64>,
    pub external_monitor_count: u32,
    pub external_monitor_standby_watts: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SleepWallPower {
    pub pc_watts: f64,
    pub display_watts: f64,
    pub total_watts: f64,
}

pub fn sleep_pc_watt_bounds(is_laptop: bool) -> (f64, f64) {
    if is_laptop {
        (LAPTOP_SLEEP_MIN_WATTS, LAPTOP_SLEEP_MAX_WATTS)
    } else {
        (DESKTOP_SLEEP_MIN_WATTS, DESKTOP_SLEEP_MAX_WATTS)
    }
}

pub fn default_pc_sleep_watts(state: SleepState, is_laptop: bool) -> f64 {
    match (state, is_laptop) {
        (SleepState::S4, _) => 0.0,
        (SleepState::S3, false) => DEFAULT_DESKTOP_S3_WATTS,
        (SleepState::S0ix, false) => DEFAULT_DESKTOP_S0IX_WATTS,
        (SleepState::S3, true) => DEFAULT_LAPTOP_AC_S3_WATTS,
        (SleepState::S0ix, true) => DEFAULT_LAPTOP_AC_S0IX_WATTS,
    }
}

/// Resolves direct AC wall standby power (PC chassis + external DPMS monitors).
/// Never passes sleep DC power through the main ATX 80 Plus efficiency curve.
pub fn resolve_sleep_wall_power(
    state: SleepState,
    ac_online: bool,
    cfg: &SleepPowerModelInput,
) -> SleepWallPower {
    if !cfg.enabled || state == SleepState::S4 || (cfg.is_laptop && !ac_online) {
        return SleepWallPower::default();
    }

    let (min_w, max_w) = sleep_pc_watt_bounds(cfg.is_laptop);
    let pc_watts = cfg
        .custom_pc_sleep_watts
        .filter(|w| w.is_finite() && *w >= 0.0)
        .map(|w| w.clamp(min_w, max_w))
        .or_else(|| {
            cfg.calibrated_pc_sleep_watts
                .filter(|w| w.is_finite() && *w > 0.0)
                .map(|w| w.clamp(min_w, max_w))
        })
        .unwrap_or_else(|| default_pc_sleep_watts(state, cfg.is_laptop));

    let per_mon = if cfg.external_monitor_standby_watts.is_finite() {
        cfg.external_monitor_standby_watts
            .clamp(0.0, MAX_EXT_MONITOR_STANDBY_WATTS)
    } else {
        DEFAULT_EXT_MONITOR_STANDBY_WATTS
    };
    let display_watts =
        ((cfg.external_monitor_count as f64) * per_mon).clamp(0.0, MAX_TOTAL_EXT_MONITOR_STANDBY_WATTS);

    SleepWallPower {
        pc_watts,
        display_watts,
        total_watts: pc_watts + display_watts,
    }
}

/// Computes wall kWh for a laptop across a sleep interval, avoiding 200% battery
/// double-counting while capturing battery recharge completed during plugged-in sleep.
#[derive(Debug, Clone, Copy)]
pub struct LaptopSleepEnergyInput {
    pub ac_start: bool,
    pub ac_end: bool,
    pub batt_start_wh: Option<f64>,
    pub batt_end_wh: Option<f64>,
    pub standby_wall_watts: f64,
    pub dt_sec: f64,
    pub charger_efficiency: f64,
}

pub fn compute_laptop_sleep_wall_kwh(input: &LaptopSleepEnergyInput) -> f64 {
    let dt_sec = if input.dt_sec.is_finite() {
        input.dt_sec.max(0.0)
    } else {
        0.0
    };
    let standby_w = if input.standby_wall_watts.is_finite() {
        input.standby_wall_watts.max(0.0)
    } else {
        0.0
    };
    let eff = if input.charger_efficiency.is_finite() {
        input.charger_efficiency.clamp(0.70, 0.98)
    } else {
        LAPTOP_CHARGER_EFFICIENCY
    };
    let standby_kwh = (standby_w * dt_sec) / 3_600_000.0;

    let (recharge_kwh, batt_gained_or_equal) = match (input.batt_start_wh, input.batt_end_wh) {
        (Some(s), Some(e)) if s.is_finite() && e.is_finite() && s >= 0.0 && e >= 0.0 => {
            (((e - s).max(0.0)) / (1000.0 * eff), e >= s)
        }
        _ => (0.0, true),
    };

    match (input.ac_start, input.ac_end) {
        (false, false) => 0.0,
        (true, true) => standby_kwh + recharge_kwh,
        (false, true) => {
            if batt_gained_or_equal {
                recharge_kwh + 0.5 * standby_kwh
            } else {
                recharge_kwh
            }
        }
        (true, false) => 0.5 * standby_kwh,
    }
}

/// Splits sleep kWh strictly across `display` (external DPMS standby) and `system` (exact remainder).
/// Guarantees `compute == 0`, `peripheral == 0`, and `compute + display + peripheral + system == sleep_kwh`
/// so zero sleep energy ever leaks into SRUM per-app attribution.
pub fn split_sleep_category_kwh(
    sleep_kwh: f64,
    display_watts: f64,
    total_watts: f64,
) -> CategoryWatts {
    let safe_kwh = if sleep_kwh.is_finite() {
        sleep_kwh.max(0.0)
    } else {
        0.0
    };
    let disp_ratio = if total_watts.is_finite() && total_watts > 0.0 && display_watts.is_finite() {
        (display_watts.max(0.0) / total_watts).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let display = safe_kwh * disp_ratio;
    let system = (safe_kwh - display).max(0.0);
    CategoryWatts {
        compute: 0.0,
        display,
        peripheral: 0.0,
        system,
    }
}

/// Active energy excluding sleep standby, preventing short-wake average-wattage explosions.
pub fn active_kwh_of(total_kwh: f64, sleep_kwh: Option<f64>) -> f64 {
    let total = if total_kwh.is_finite() {
        total_kwh.max(0.0)
    } else {
        0.0
    };
    let sleep = sleep_kwh
        .filter(|v| v.is_finite())
        .map(|v| v.max(0.0))
        .unwrap_or(0.0);
    (total - sleep).max(0.0)
}

/// Active average wattage (W) computed strictly from active kWh / active_sec.
pub fn active_avg_watts(total_kwh: f64, sleep_kwh: Option<f64>, active_sec: f64) -> Option<f64> {
    if !active_sec.is_finite() || active_sec <= 0.0 {
        return None;
    }
    let act_kwh = active_kwh_of(total_kwh, sleep_kwh);
    if act_kwh <= 0.0 {
        return None;
    }
    Some((act_kwh * 3_600_000.0) / active_sec)
}

/// Result of idempotently reconciling Event Log sleep + active backfill against an HourBucket.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct HourReconcileOutput {
    pub delta_sleep_sec: f64,
    pub delta_sleep_kwh: f64,
    pub next_sleep_sec: f64,
    pub next_sleep_kwh: f64,
    pub delta_bf_sec: f64,
    pub next_bf_sec: f64,
}

/// Enforces the 3-state hour simplex `live_sec + next_bf_sec + next_sleep_sec <= 3600`
/// with dominance `Live > Sleep > Backfilled Active`, high-water idempotence, multi-nap
/// additivity, and `.evtx` eviction safety (never shrinks already-persisted sleep/backfill).
pub fn reconcile_hour_bucket_sleep_and_active(
    live_sec: f64,
    prev_bf_sec: f64,
    prev_sleep_sec: f64,
    prev_sleep_kwh: f64,
    event_on_sec: f64,
    event_sleep_sec: f64,
    event_sleep_kwh: f64,
) -> HourReconcileOutput {
    let l = live_sec.clamp(0.0, 3600.0);
    let s_prev = prev_sleep_sec.clamp(0.0, (3600.0 - l).max(0.0));
    let s_prev_kwh = prev_sleep_kwh.max(0.0);
    let b_prev = prev_bf_sec.clamp(0.0, (3600.0 - l - s_prev).max(0.0));

    let ev_sleep_sec = event_sleep_sec.clamp(0.0, 3600.0);
    let ev_sleep_kwh = event_sleep_kwh.max(0.0);
    let ev_on_sec = event_on_sec.clamp(0.0, 3600.0);

    let s_cap = (3600.0 - l).max(0.0);
    let s_target = ev_sleep_sec.min(s_cap);
    let raw_delta_s = (s_target - s_prev).max(0.0);

    let (delta_sleep_sec, delta_sleep_kwh, next_sleep_sec, next_sleep_kwh) =
        if raw_delta_s > 1.0 && ev_sleep_sec > 0.0 {
            let desired_kwh = ev_sleep_kwh * (s_target / ev_sleep_sec);
            let d_kwh = (desired_kwh - s_prev_kwh).max(0.0);
            (raw_delta_s, d_kwh, s_prev + raw_delta_s, s_prev_kwh + d_kwh)
        } else {
            (0.0, 0.0, s_prev, s_prev_kwh)
        };

    // Active backfill fills only remaining room after Live + Sleep
    let b_cap = (3600.0 - l - next_sleep_sec).max(0.0);
    let b_target = (ev_on_sec - l).max(0.0).min(b_cap);
    let raw_delta_b = (b_target - b_prev).max(0.0);
    let (delta_bf_sec, next_bf_sec) = if raw_delta_b > 10.0 {
        (raw_delta_b, b_prev + raw_delta_b)
    } else {
        (0.0, b_prev)
    };

    HourReconcileOutput {
        delta_sleep_sec,
        delta_sleep_kwh,
        next_sleep_sec,
        next_sleep_kwh,
        delta_bf_sec,
        next_bf_sec,
    }
}

/// Output of trimming overlapping backfill / sleep when live ticks advance in an HourBucket.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LiveEncroachmentResult {
    pub next_live_sec: f64,
    pub next_bf_sec: f64,
    pub active_energy_cut_frac: f64,
    pub next_sleep_sec: f64,
    pub sleep_energy_trim_kwh: f64,
    pub trimmed_any: bool,
}

/// Computes exact encroachment trimming when a live tick advances `live_sec` by `dt_sec`:
/// 1. `backfilled_sec` absorbs overlap FIRST (never touching `sleep_kwh`).
/// 2. Only if `backfilled_sec` reaches 0 and `next_live + prev_sleep > 3600`, `sleep_sec` is trimmed.
pub fn compute_live_tick_encroachment(
    prev_live_sec: f64,
    prev_bf_sec: f64,
    prev_sleep_sec: f64,
    prev_sleep_kwh: f64,
    dt_sec: f64,
) -> LiveEncroachmentResult {
    let l_prev = prev_live_sec.clamp(0.0, 3600.0);
    let b_prev = prev_bf_sec.max(0.0);
    let s_prev = prev_sleep_sec.max(0.0);
    let s_prev_kwh = prev_sleep_kwh.max(0.0);
    let next_live_sec = (l_prev + dt_sec.max(0.0)).min(3600.0);

    let mut next_bf_sec = b_prev;
    let mut active_energy_cut_frac = 0.0;
    let mut trimmed_any = false;

    // 1. Trim backfilled active seconds first
    let max_bf_allowed = (3600.0 - next_live_sec - s_prev).max(0.0);
    if b_prev > 0.0 && b_prev > max_bf_allowed {
        next_bf_sec = max_bf_allowed;
        let prev_active_total = l_prev + b_prev;
        if prev_active_total > 0.0 {
            let cut_sec = (b_prev - next_bf_sec).max(0.0);
            active_energy_cut_frac = (cut_sec / prev_active_total).clamp(0.0, 1.0);
        }
        trimmed_any = true;
    }

    // 2. Only trim sleep seconds if live alone leaves < s_prev (meaning next_bf_sec == 0)
    let mut next_sleep_sec = s_prev;
    let mut sleep_energy_trim_kwh = 0.0;
    let max_sleep_allowed = (3600.0 - next_live_sec).max(0.0);
    if s_prev > 0.0 && s_prev > max_sleep_allowed {
        next_sleep_sec = max_sleep_allowed;
        let keep_ratio = (next_sleep_sec / s_prev).clamp(0.0, 1.0);
        sleep_energy_trim_kwh = (s_prev_kwh * (1.0 - keep_ratio)).max(0.0);
        trimmed_any = true;
    }

    LiveEncroachmentResult {
        next_live_sec,
        next_bf_sec,
        active_energy_cut_frac,
        next_sleep_sec,
        sleep_energy_trim_kwh,
        trimmed_any,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlugCounterKind {
    LifetimeKwh,
    DailyResetKwh,
}

#[derive(Debug, Clone, Copy)]
pub struct SmartPlugSleepGapInput {
    pub counter_kind: PlugCounterKind,
    pub c0_kwh: f64,
    pub c1_kwh: f64,
    pub same_local_day: bool,
    pub same_local_month: bool,
    pub month0_kwh: Option<f64>,
    pub month1_kwh: Option<f64>,
    pub dt_sec: f64,
    pub dt_post_midnight_sec: f64,
    pub other_strip_watts: f64,
    pub model_total_sleep_watts: f64,
    pub ext_display_standby_watts: f64,
    pub is_laptop: bool,
    pub sleep_state: SleepState,
    pub prev_calibrated_pc_watts: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SmartPlugSleepGapOutput {
    pub sleep_kwh: f64,
    pub effective_wall_watts: f64,
    pub used_plug_counter: bool,
    pub updated_calibrated_pc_watts: Option<f64>,
}

/// Computes physical sanity envelope `[p_min, p_max]` for total PC + external monitor sleep watts.
pub fn smart_plug_sleep_sanity_bounds(
    state: SleepState,
    is_laptop: bool,
    ext_display_standby_watts: f64,
) -> (f64, f64) {
    let ext_w = ext_display_standby_watts.clamp(0.0, MAX_TOTAL_EXT_MONITOR_STANDBY_WATTS);
    let (pc_min, pc_max) = match (state, is_laptop) {
        (SleepState::S4, _) => (0.0, 0.0),
        (SleepState::S3, false) => (0.2, 20.0),
        (SleepState::S0ix, false) => (0.5, 30.0),
        (SleepState::S3, true) => (0.2, 8.0),
        (SleepState::S0ix, true) => (0.3, 12.0),
    };
    (pc_min, pc_max + ext_w * 2.0)
}

/// Reconciles a LAN Smart Plug cumulative kWh delta across a verified sleep gap,
/// safely rejecting counter resets, shared power strip spikes, or invalid timestamps,
/// and optionally updating the EWMA self-calibrated PC standby wattage.
pub fn reconcile_smart_plug_sleep_gap(input: &SmartPlugSleepGapInput) -> SmartPlugSleepGapOutput {
    let dt_sec = if input.dt_sec.is_finite() {
        input.dt_sec.max(0.0)
    } else {
        0.0
    };
    if dt_sec <= 0.0 || input.sleep_state == SleepState::S4 {
        return SmartPlugSleepGapOutput {
            sleep_kwh: 0.0,
            effective_wall_watts: 0.0,
            used_plug_counter: false,
            updated_calibrated_pc_watts: input.prev_calibrated_pc_watts,
        };
    }

    let (p_min, p_max) = smart_plug_sleep_sanity_bounds(
        input.sleep_state,
        input.is_laptop,
        input.ext_display_standby_watts,
    );
    let safe_model_w = if input.model_total_sleep_watts.is_finite() {
        input.model_total_sleep_watts.clamp(p_min, p_max)
    } else {
        p_min
    };
    let p_other = if input.other_strip_watts.is_finite() {
        input.other_strip_watts.max(0.0)
    } else {
        0.0
    };

    // 1. Validate raw cumulative counter delta
    let valid_delta_kwh: Option<f64> = if input.c0_kwh.is_finite() && input.c1_kwh.is_finite() {
        match input.counter_kind {
            PlugCounterKind::LifetimeKwh => {
                if input.c1_kwh >= input.c0_kwh && input.c0_kwh >= 0.0 {
                    Some(input.c1_kwh - input.c0_kwh)
                } else {
                    None
                }
            }
            PlugCounterKind::DailyResetKwh => {
                if input.same_local_day && input.c1_kwh >= input.c0_kwh && input.c0_kwh >= 0.0 {
                    Some(input.c1_kwh - input.c0_kwh)
                } else if !input.same_local_day {
                    if input.same_local_month {
                        if let (Some(m0), Some(m1)) = (input.month0_kwh, input.month1_kwh) {
                            if m0.is_finite() && m1.is_finite() && m1 >= m0 && m0 >= 0.0 {
                                Some(m1 - m0)
                            } else {
                                None
                            }
                        } else if input.c1_kwh >= 0.0 && input.dt_post_midnight_sec >= 60.0 {
                            let post_w = (input.c1_kwh * 3_600_000.0) / input.dt_post_midnight_sec;
                            Some((post_w * dt_sec) / 3_600_000.0)
                        } else {
                            None
                        }
                    } else if input.c1_kwh >= 0.0 && input.dt_post_midnight_sec >= 60.0 {
                        let post_w = (input.c1_kwh * 3_600_000.0) / input.dt_post_midnight_sec;
                        Some((post_w * dt_sec) / 3_600_000.0)
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
        }
    } else {
        None
    };

    // 2. Apply shared-strip subtraction & physical sanity gate
    if let Some(delta_c) = valid_delta_kwh {
        let p_net = (delta_c * 3_600_000.0) / dt_sec - p_other;
        if p_net.is_finite() && p_net >= p_min && p_net <= p_max {
            let sleep_kwh = (p_net * dt_sec) / 3_600_000.0;
            let updated_cal = if dt_sec >= SMART_PLUG_CALIBRATION_MIN_SEC {
                let (pc_min, pc_max) = sleep_pc_watt_bounds(input.is_laptop);
                let measured_pc_w = (p_net - input.ext_display_standby_watts.max(0.0)).clamp(pc_min, pc_max);
                let next_ewma = match input.prev_calibrated_pc_watts.filter(|v| v.is_finite() && *v > 0.0) {
                    Some(prev) => {
                        (1.0 - SMART_PLUG_CALIBRATION_ALPHA) * prev
                            + SMART_PLUG_CALIBRATION_ALPHA * measured_pc_w
                    }
                    None => measured_pc_w,
                };
                Some((next_ewma.clamp(pc_min, pc_max) * 100.0).round() / 100.0)
            } else {
                input.prev_calibrated_pc_watts
            };
            return SmartPlugSleepGapOutput {
                sleep_kwh,
                effective_wall_watts: p_net,
                used_plug_counter: true,
                updated_calibrated_pc_watts: updated_cal,
            };
        }
    }

    // Fallback to physically bounded model
    SmartPlugSleepGapOutput {
        sleep_kwh: (safe_model_w * dt_sec) / 3_600_000.0,
        effective_wall_watts: safe_model_w,
        used_plug_counter: false,
        updated_calibrated_pc_watts: input.prev_calibrated_pc_watts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_and_laptop_sleep_wall_power_defaults_and_bounds() {
        let desk_cfg = SleepPowerModelInput {
            enabled: true,
            is_laptop: false,
            custom_pc_sleep_watts: None,
            calibrated_pc_sleep_watts: None,
            external_monitor_count: 2,
            external_monitor_standby_watts: 0.5,
        };
        let s3 = resolve_sleep_wall_power(SleepState::S3, true, &desk_cfg);
        assert!((s3.pc_watts - 3.5).abs() < 1e-9);
        assert!((s3.display_watts - 1.0).abs() < 1e-9);
        assert!((s3.total_watts - 4.5).abs() < 1e-9);

        let s4 = resolve_sleep_wall_power(SleepState::S4, true, &desk_cfg);
        assert_eq!(s4.total_watts, 0.0);

        let lap_cfg = SleepPowerModelInput {
            is_laptop: true,
            ..desk_cfg
        };
        // Laptop on battery -> 0 W AC (no double counting!)
        let lap_batt = resolve_sleep_wall_power(SleepState::S0ix, false, &lap_cfg);
        assert_eq!(lap_batt.total_watts, 0.0);

        // Laptop on AC -> 2.2 W + 1.0 W monitors
        let lap_ac = resolve_sleep_wall_power(SleepState::S0ix, true, &lap_cfg);
        assert!((lap_ac.pc_watts - 2.2).abs() < 1e-9);
        assert!((lap_ac.total_watts - 3.2).abs() < 1e-9);
    }

    #[test]
    fn laptop_sleep_battery_energy_prevents_double_counting_and_captures_sleep_recharge() {
        // Case 1: Unplugged -> Unplugged = 0 kWh AC
        let e1 = compute_laptop_sleep_wall_kwh(&LaptopSleepEnergyInput {
            ac_start: false,
            ac_end: false,
            batt_start_wh: Some(50.0),
            batt_end_wh: Some(46.0),
            standby_wall_watts: 2.2,
            dt_sec: 28_800.0,
            charger_efficiency: 0.88,
        });
        assert_eq!(e1, 0.0);

        // Case 2: Plugged in -> Plugged in with 20 Wh recharge during 8h sleep
        let e2 = compute_laptop_sleep_wall_kwh(&LaptopSleepEnergyInput {
            ac_start: true,
            ac_end: true,
            batt_start_wh: Some(30.0),
            batt_end_wh: Some(50.0),
            standby_wall_watts: 1.2,
            dt_sec: 28_800.0,
            charger_efficiency: 0.88,
        });
        let expected = (1.2 * 28_800.0) / 3_600_000.0 + 20.0 / (1000.0 * 0.88);
        assert!((e2 - expected).abs() < 1e-12);
    }

    #[test]
    fn hour_reconciliation_is_idempotent_and_simplex_bounded() {
        let r1 = reconcile_hour_bucket_sleep_and_active(
            600.0, 0.0, 0.0, 0.0, 1200.0, 2000.0, 0.0025,
        );
        assert!((r1.next_sleep_sec - 2000.0).abs() < 1e-9);
        assert!((r1.next_bf_sec - 600.0).abs() < 1e-9);
        assert!(600.0 + r1.next_bf_sec + r1.next_sleep_sec <= 3600.0 + 1e-9);

        // Second pass must be exact no-op
        let r2 = reconcile_hour_bucket_sleep_and_active(
            600.0,
            r1.next_bf_sec,
            r1.next_sleep_sec,
            r1.next_sleep_kwh,
            1200.0,
            2000.0,
            0.0025,
        );
        assert_eq!(r2.delta_sleep_sec, 0.0);
        assert_eq!(r2.delta_sleep_kwh, 0.0);
        assert_eq!(r2.delta_bf_sec, 0.0);
    }

    #[test]
    fn smart_plug_reconciliation_enforces_envelope_and_calibrates_ewma() {
        // Normal 2h sleep at 4.0 W total (0.008 kWh) with 0.5 W monitor -> 3.5 W PC
        let out = reconcile_smart_plug_sleep_gap(&SmartPlugSleepGapInput {
            counter_kind: PlugCounterKind::LifetimeKwh,
            c0_kwh: 10.0,
            c1_kwh: 10.008,
            same_local_day: true,
            same_local_month: true,
            month0_kwh: None,
            month1_kwh: None,
            dt_sec: 7200.0,
            dt_post_midnight_sec: 0.0,
            other_strip_watts: 0.0,
            model_total_sleep_watts: 4.5,
            ext_display_standby_watts: 0.5,
            is_laptop: false,
            sleep_state: SleepState::S3,
            prev_calibrated_pc_watts: Some(4.0),
        });
        assert!(out.used_plug_counter);
        assert!((out.sleep_kwh - 0.008).abs() < 1e-9);
        // EWMA: 0.8 * 4.0 + 0.2 * 3.5 = 3.9
        assert!((out.updated_calibrated_pc_watts.unwrap() - 3.9).abs() < 1e-9);

        // Counter reset (c1 < c0) falls back to model
        let reset = reconcile_smart_plug_sleep_gap(&SmartPlugSleepGapInput {
            counter_kind: PlugCounterKind::LifetimeKwh,
            c0_kwh: 10.0,
            c1_kwh: 0.001,
            same_local_day: true,
            same_local_month: true,
            month0_kwh: None,
            month1_kwh: None,
            dt_sec: 7200.0,
            dt_post_midnight_sec: 0.0,
            other_strip_watts: 0.0,
            model_total_sleep_watts: 4.5,
            ext_display_standby_watts: 0.5,
            is_laptop: false,
            sleep_state: SleepState::S3,
            prev_calibrated_pc_watts: Some(4.0),
        });
        assert!(!reset.used_plug_counter);
        assert!((reset.effective_wall_watts - 4.5).abs() < 1e-9);
        assert_eq!(reset.updated_calibrated_pc_watts, Some(4.0));
    }
}

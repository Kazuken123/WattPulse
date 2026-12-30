//! One in-memory window shared by the dashboard and the native Game HUD.
use crate::types::{CpuTempSource, GpuTempSource, RawSensorTick, ThermalHistory, ThermalSample};

pub const WINDOW_MS: i64 = 60_000;
pub const MAX_SAMPLES: usize = 241; // Includes both endpoints at 250 ms.
pub const MAX_GAP_MS: i64 = 4_500; // Three normal collector intervals.

fn reading(c: f64) -> Option<f64> {
    (1.0..=130.0).contains(&c).then_some(c)
}

impl ThermalHistory {
    pub fn observe(&mut self, raw: &RawSensorTick) {
        let ts = raw.ts;
        if ts <= 0 || self.samples.back().is_some_and(|s| ts < s.ts) {
            *self = Self::default();
        }
        if ts <= 0 || self.samples.back().is_some_and(|s| ts == s.ts) {
            return;
        }
        while self.samples.len() >= MAX_SAMPLES
            || self.samples.front().is_some_and(|s| ts - s.ts > WINDOW_MS)
        {
            self.samples.pop_front();
        }

        // Power sensor flags describe watts, not the independent temperature sensors.
        // Never splice a board/ACPI zone or an aging service sample into a package line.
        let cpu = raw.cpu_temp_source.unwrap_or_default();
        let gpu = raw.gpu_temp_source.unwrap_or_default();
        let fresh = match cpu {
            CpuTempSource::ShmIntelMsr | CpuTempSource::ShmAmdSmn => {
                raw.cpu_temp_age_ms.is_some_and(|age| (0..SHM_WARN_MS).contains(&age))
            }
            _ => true,
        };
        let cpu_c = reading(raw.cpu_temp_c).filter(|_| cpu.is_package() && fresh);
        let gpu_c = reading(raw.gpu_temp_c).filter(|_| gpu != GpuTempSource::None);

        // A temporary loss leaves a gap. A different sensor starts its own series,
        // without throwing away the unaffected channel or disclosing hardware IDs.
        if cpu_c.is_some() && (self.cpu_source != cpu || self.ids.cpu != raw.thermal_ids.cpu) {
            for sample in &mut self.samples {
                sample.cpu_c = None;
            }
            self.cpu_source = cpu;
            self.ids.cpu.clone_from(&raw.thermal_ids.cpu);
        }
        if gpu_c.is_some() && (self.gpu_source != gpu || self.ids.gpu != raw.thermal_ids.gpu) {
            for sample in &mut self.samples {
                sample.gpu_c = None;
            }
            self.gpu_source = gpu;
            self.ids.gpu.clone_from(&raw.thermal_ids.gpu);
        }
        self.samples.push_back(ThermalSample { ts, cpu_c, gpu_c });
    }
}

#[cfg(windows)]
const SHM_WARN_MS: i64 = crate::thermal::SHM_WARN_AGE_MS;
#[cfg(not(windows))]
const SHM_WARN_MS: i64 = 4_000;

// Stable 20 °C divisions, extending only when a real value falls outside 20–100 °C.
pub fn bounds(history: &ThermalHistory) -> (f64, f64) {
    let mut low = 20.0_f64;
    let mut high = 100.0_f64;
    for sample in &history.samples {
        for c in [sample.cpu_c, sample.gpu_c].into_iter().flatten() {
            low = low.min(c);
            high = high.max(c);
        }
    }
    ((low / 20.0).floor() * 20.0, (high / 20.0).ceil() * 20.0)
}

pub fn project(age_ms: i64, c: f64, (low, high): (f64, f64)) -> (f64, f64) {
    (1.0 - age_ms as f64 / WINDOW_MS as f64, (high - c) / (high - low))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tick(ts: i64, cpu: f64, gpu: f64) -> RawSensorTick {
        RawSensorTick {
            ts, cpu_temp_c: cpu, gpu_temp_c: gpu,
            cpu_temp_source: Some(CpuTempSource::IntelMsr),
            gpu_temp_source: Some(GpuTempSource::Nvml),
            ..Default::default()
        }
    }

    #[test]
    fn raw_steps_gaps_and_identity_are_independent_of_power_and_utilization() {
        let mut h = ThermalHistory::default();
        h.observe(&tick(1000, 82.0, 75.0));
        h.observe(&tick(1250, 68.0, 61.0));
        h.observe(&tick(1250, 42.0, 42.0));
        assert_eq!(h.samples.len(), 2);
        assert_eq!(h.samples[0].cpu_c, Some(82.0));
        assert_eq!(h.samples[1].cpu_c, Some(68.0));
        assert_eq!(h.samples[1].gpu_c, Some(61.0));

        h.observe(&tick(1500, f64::NAN, 0.0));
        let mut raw = tick(1750, 46.0, 82.0);
        raw.cpu_temp_source = Some(CpuTempSource::AcpiZone);
        raw.gpu_temp_source = None;
        h.observe(&raw);
        h.observe(&tick(2000, 65.0, 66.0));
        for i in 2..=3 {
            assert!(h.samples[i].cpu_c.is_none() && h.samples[i].gpu_c.is_none());
        }
        assert_eq!(h.samples[0].gpu_c, Some(75.0));
        let mut new_gpu = tick(2250, 65.0, 61.0);
        new_gpu.thermal_ids.gpu = "same-model-different-luid".into();
        h.observe(&new_gpu);
        assert!(h.samples[4].gpu_c.is_none());
        assert_eq!(h.samples[4].cpu_c, Some(65.0));
        let mut shm = tick(2500, 74.0, 0.0);
        shm.cpu_temp_source = Some(CpuTempSource::ShmIntelMsr);
        shm.cpu_temp_age_ms = Some(4000);
        h.observe(&shm);
        assert_eq!(h.samples[6].cpu_c, None);
        shm.ts = 2750;
        shm.cpu_temp_age_ms = Some(100);
        h.observe(&shm);
        assert_eq!(h.samples[5].cpu_c, None);
        assert_eq!(h.samples[5].gpu_c, Some(61.0));
        assert_eq!(h.samples[7].cpu_c, Some(74.0));
        let json = serde_json::to_value(&h).unwrap();
        assert_eq!(json["cpuSource"], "shm-intel-msr");
        assert_eq!(json["gpuSource"], "nvml");
        assert_eq!(json["samples"][7]["cpuC"], 74.0);
        assert!(json["samples"][7]["gpuC"].is_null());
        assert!(!json.to_string().contains("luid"));
    }

    #[test]
    fn history_is_bounded_and_resets_on_clock_rollback() {
        let mut h = ThermalHistory::default();
        for ts in 1..=1000 {
            h.observe(&tick(ts, 52.5, 71.0));
        }
        assert_eq!(h.samples.len(), MAX_SAMPLES);
        h.observe(&tick(61_000, 52.5, 71.0));
        assert_eq!(h.samples.front().unwrap().ts, 1000);
        h.observe(&tick(121_001, 50.0, 61.0));
        assert_eq!(h.samples.len(), 1);
        h.observe(&tick(10, 60.0, 71.0));
        assert_eq!(h.samples.len(), 1);
        assert_eq!(h.samples[0].ts, 10);
    }
}

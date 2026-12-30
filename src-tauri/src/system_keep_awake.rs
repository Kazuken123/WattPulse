use crate::types::{ComputeProcessSample, IdleAutomationPolicy};

const MIN_SAMPLE_GAP_MS: i64 = 1_000;
pub const MAX_SAMPLE_GAP_MS: i64 = 5_000;
const RELEASE_GRACE_MS: i64 = 10_000;
const ACTIVE_PCT: f64 = 8.0;

pub fn policy_enabled(policy: &IdleAutomationPolicy) -> bool {
    policy.enabled && policy.keep_system_awake_for_compute && !policy.dry_run
}

pub fn is_active(sample: &ComputeProcessSample) -> bool {
    // CPU share is normalized across logical CPUs. GPU values come from this PID's
    // busiest matching engine. Video decode, 3D, and video processing are excluded.
    let loaded = |pct: f64| (ACTIVE_PCT..=100.0).contains(&pct);
    match sample.exe_name.as_str() {
        "ollama.exe" | "ollama_llama_server.exe" | "llama-server.exe" | "llmster.exe" => {
            loaded(sample.cpu_pct) || loaded(sample.gpu_compute_pct)
        }
        "handbrakecli.exe" => loaded(sample.cpu_pct) || loaded(sample.gpu_encode_pct),
        "blender.exe" => loaded(sample.gpu_compute_pct),
        "ffmpeg.exe" => loaded(sample.gpu_encode_pct),
        _ => false,
    }
}

#[derive(Default)]
pub struct SystemKeepAwakePolicy {
    previous_ms: Option<i64>,
    previous_active: Vec<(u32, String, u64)>,
    last_confirmed_ms: Option<i64>,
}

impl SystemKeepAwakePolicy {
    /// Returns the maximum lease for this tick, in milliseconds. A zero lease releases it.
    pub fn update(&mut self, enabled: bool, now_ms: i64, samples: &[ComputeProcessSample]) -> u64 {
        if !enabled {
            *self = Self::default();
            return 0;
        }
        let continuous = self.previous_ms.is_some_and(|previous| {
            (MIN_SAMPLE_GAP_MS..=MAX_SAMPLE_GAP_MS).contains(&now_ms.saturating_sub(previous))
        });
        if !continuous {
            *self = Self::default();
        }
        let active: Vec<_> = samples
            .iter()
            .filter(|sample| sample.pid > 0 && is_active(sample))
            .filter_map(|sample| {
                let token = sample.creation_filetime.as_deref()?;
                if token.len() != 16
                    || !token
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                {
                    return None;
                }
                let creation = u64::from_str_radix(token, 16)
                    .ok()
                    .filter(|&value| value != 0)?;
                Some((sample.pid, sample.exe_name.clone(), creation))
            })
            .collect();
        if active
            .iter()
            .any(|process| self.previous_active.contains(process))
        {
            self.last_confirmed_ms = Some(now_ms);
        }
        self.previous_active = active;
        self.previous_ms = Some(now_ms);
        self.last_confirmed_ms.map_or(0, |last| {
            (RELEASE_GRACE_MS - now_ms.saturating_sub(last)).clamp(0, MAX_SAMPLE_GAP_MS) as u64
        })
    }
}

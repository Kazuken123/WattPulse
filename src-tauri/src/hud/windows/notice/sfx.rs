//! Procedural cozy cat & wooden-sign foley SFX for the mascot notification.
//! Synthesizes in-memory PCM16 WAV buffers (zero external files, zero Windows
//! notification ding/bell chimes) and plays them asynchronously via WinMM.
use std::f32::consts::TAU;
use std::sync::OnceLock;

pub(super) const SAMPLE_RATE: u32 = 44_100;
/// Normal animated Act 2 timestamp where the cat swings the sign board out.
pub(super) const SIGN_RAISE_NORMAL_MS: u64 = 440;
/// Urgent animated timestamp right after the cat springs up with the sign.
pub(super) const SIGN_RAISE_URGENT_MS: u64 = 270;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SfxCue {
    CatAppear,
    SignRaise,
    CatRetract,
}

/// Tracks one-shot SFX transitions across a single mascot sign lifecycle so
/// hover pauses, theme changes, and DPI recreations never replay sounds.
#[derive(Debug, Clone, Copy)]
pub(super) struct CueTracker {
    appear_played: bool,
    sign_played: bool,
    retract_played: bool,
    sign_raise_ms: u64,
    exit_ms: u64,
}

impl CueTracker {
    pub(super) fn new(elapsed: u64, exit_ms: u64, animated: bool, urgent: bool) -> Self {
        let sign_raise_ms = if !animated {
            u64::MAX
        } else if urgent {
            SIGN_RAISE_URGENT_MS
        } else {
            SIGN_RAISE_NORMAL_MS
        };
        Self {
            appear_played: elapsed > 0,
            sign_played: !animated || elapsed >= sign_raise_ms,
            retract_played: elapsed >= exit_ms,
            sign_raise_ms,
            exit_ms,
        }
    }

    pub(super) fn set_exit_ms(&mut self, exit_ms: u64) {
        self.exit_ms = exit_ms;
    }

    pub(super) fn update(&mut self, ms: u64) -> Option<SfxCue> {
        if !self.appear_played {
            self.appear_played = true;
            return Some(SfxCue::CatAppear);
        }
        if !self.sign_played && ms >= self.sign_raise_ms && ms < self.exit_ms {
            self.sign_played = true;
            return Some(SfxCue::SignRaise);
        }
        if !self.retract_played && ms >= self.exit_ms {
            self.retract_played = true;
            return Some(SfxCue::CatRetract);
        }
        None
    }

    pub(super) fn trigger_retract(&mut self) -> Option<SfxCue> {
        if !self.retract_played {
            self.retract_played = true;
            return Some(SfxCue::CatRetract);
        }
        None
    }
}

struct Rng(u32);

impl Rng {
    fn next_f32(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

/// Use the low-pass output of the two-pole filter to keep hiss out of the foley.
struct Lowpass {
    low: f32,
    band: f32,
}

impl Lowpass {
    fn new() -> Self {
        Self {
            low: 0.0,
            band: 0.0,
        }
    }

    fn process(&mut self, input: f32, freq_hz: f32, q: f32) -> f32 {
        let f =
            (2.0 * (std::f32::consts::PI * freq_hz / SAMPLE_RATE as f32).sin()).clamp(0.001, 0.95);
        let damp = (1.0 / q.max(0.5)).clamp(0.05, 2.0);
        let high = input - self.low - damp * self.band;
        self.band += f * high;
        self.low += f * self.band;
        self.low
    }
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if edge1 <= edge0 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A padded paw brush that blends into a low, gently rising "mrrp".
fn synthesize_cat_appear() -> Vec<f32> {
    let dur = 0.245_f32;
    let n = (dur * SAMPLE_RATE as f32) as usize;
    let mut out = vec![0.0_f32; n];
    let mut rng = Rng(0xCA71_A991);
    let mut paw = Lowpass::new();
    let mut breath = Lowpass::new();

    let mut paw_phase = 0.0_f32;
    let mut cat_phase = 0.0_f32;

    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / SAMPLE_RATE as f32;
        let mut s = 0.0_f32;

        // Let the paw fade under the voice instead of cutting off mid-cycle.
        if t < 0.080 {
            let env = smoothstep(0.0, 0.030, t) * (1.0 - smoothstep(0.030, 0.080, t));
            let f_paw = 165.0 + 95.0 * smoothstep(0.0, 0.080, t);
            paw_phase += TAU * f_paw / SAMPLE_RATE as f32;
            let brush = paw.process(rng.next_f32(), 620.0, 0.8) * 0.16;
            s += (paw_phase.sin() * 0.18 + brush) * env;
        }

        // Keep the original voice entry at 34 ms and settle before the sign.
        let tc = t - 0.034;
        if tc >= 0.0 && tc < 0.206 {
            let u = (tc / 0.206).min(1.0);
            let f0 = 310.0 + 150.0 * smoothstep(0.0, 0.56, u) - 90.0 * smoothstep(0.56, 1.0, u);
            // Keep a little throat roll as the voice rises.
            let trill_depth = 0.17 * (1.0 - smoothstep(0.25, 0.90, u));
            let trill_mod = 1.0 - trill_depth * 0.5 * (1.0 - (TAU * 27.0 * tc).cos());
            let f_inst = f0 * (1.0 + 0.018 * (TAU * 27.0 * tc).sin() * (1.0 - u));
            cat_phase += TAU * f_inst / SAMPLE_RATE as f32;

            let vocal = cat_phase.sin() * 0.62
                + (2.0 * cat_phase).sin() * 0.13
                + (3.0 * cat_phase).sin() * 0.025;
            let air = breath.process(rng.next_f32(), 900.0, 0.9) * 0.07;
            let env = smoothstep(0.0, 0.052, tc) * (1.0 - smoothstep(0.103, 0.206, tc));
            s += (vocal + air) * env * trill_mod * 0.72;
        }

        *slot = s;
    }
    out
}

/// Sign raise: a soft air sweep and two muted wooden taps.
fn synthesize_sign_raise() -> Vec<f32> {
    let dur = 0.205_f32;
    let n = (dur * SAMPLE_RATE as f32) as usize;
    let mut out = vec![0.0_f32; n];
    let mut rng = Rng(0x5160_B0AD);
    let mut air = Lowpass::new();
    let mut slide_phase = 0.0_f32;

    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / SAMPLE_RATE as f32;
        let mut s = 0.0_f32;

        if t < 0.118 {
            let u = t / 0.118;
            let env = smoothstep(0.0, 0.040, t) * (1.0 - smoothstep(0.072, 0.118, t));
            let sweep_hz = 290.0 + 520.0 * (u * u);
            let whoosh = air.process(rng.next_f32(), sweep_hz, 0.9) * 0.68;
            let f_slide = 145.0 + 175.0 * u;
            slide_phase += TAU * f_slide / SAMPLE_RATE as f32;
            let grip = slide_phase.sin() * 0.12;
            s += (whoosh + grip) * env;
        }

        // Round both contacts and fade the bounce fully before the buffer ends.
        let wood_tap = |dt: f32, base_hz: f32| -> f32 {
            if !(0.0..0.070).contains(&dt) {
                return 0.0;
            }
            let env = smoothstep(0.0, 0.014, dt) * (1.0 - smoothstep(0.040, 0.070, dt));
            let m1 = (TAU * base_hz * dt).sin() * (-dt / 0.026).exp() * 0.62;
            let m2 = (TAU * (base_hz * 1.88) * dt).sin() * (-dt / 0.016).exp() * 0.20;
            (m1 + m2) * env
        };

        s += wood_tap(t - 0.102, 208.0) * 0.86;
        s += wood_tap(t - 0.132, 238.0) * 0.28;

        *slot = s;
    }
    out
}

/// Cat retract ("vù-tụt"): brief anticipation rustle, descending tuck-away air
/// whoosh + downward cat-slide glide, and a soft cushioned duck-under thump.
fn synthesize_cat_retract() -> Vec<f32> {
    let dur = 0.240_f32;
    let n = (dur * SAMPLE_RATE as f32) as usize;
    let mut out = vec![0.0_f32; n];
    let mut rng = Rng(0xAE7A_C701);
    let mut air = Lowpass::new();
    let mut voice_phase = 0.0_f32;
    let mut thump_phase = 0.0_f32;

    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f32 / SAMPLE_RATE as f32;
        let mut s = 0.0_f32;

        // Phase A (0..42ms): tiny upward anticipation rustle matching art.rs exit nudge
        if t < 0.045 {
            let u = (t / 0.042).min(1.0);
            let env = smoothstep(0.0, 0.020, t) * (1.0 - smoothstep(0.022, 0.042, t));
            let nudge = (TAU * (305.0 + 45.0 * u) * t).sin() * 0.13;
            s += nudge * env;
        }

        // Phase B (36..226ms): smooth downward tuck-away swish + soft falling cat-drop
        let td = t - 0.036;
        if td >= 0.0 && td < 0.192 {
            let u = (td / 0.192).min(1.0);
            let swish_hz = 720.0 - 470.0 * smoothstep(0.0, 1.0, u);
            let swish_env = smoothstep(0.0, 0.040, td) * (1.0 - smoothstep(0.105, 0.192, td));
            let swish = air.process(rng.next_f32(), swish_hz, 0.9) * 0.36 * swish_env;

            // Gentle downward rounded voice glide ("bwoop")
            let f_drop = 410.0 - 190.0 * smoothstep(0.0, 1.0, u);
            voice_phase += TAU * f_drop / SAMPLE_RATE as f32;
            let voice = voice_phase.sin() * 0.68 + (2.0 * voice_phase).sin() * 0.12;
            let voice_env = smoothstep(0.0, 0.042, td) * (1.0 - smoothstep(0.094, 0.186, td));
            s += swish + voice * voice_env * 0.42;
        }

        // Phase C (180..235ms): cushioned tuck-under thump as the cat disappears
        let tb = t - 0.180;
        if tb >= 0.0 && tb < 0.056 {
            let u = (tb / 0.056).min(1.0);
            let f_thump = 152.0 - 68.0 * u;
            thump_phase += TAU * f_thump / SAMPLE_RATE as f32;
            let env = smoothstep(0.0, 0.016, tb) * (1.0 - smoothstep(0.016, 0.056, tb));
            s += thump_phase.sin() * env * 0.18;
        }

        *slot = s;
    }
    out
}

fn encode_wav_pcm16(raw: &[f32]) -> Vec<u8> {
    let n = raw.len();
    let fade_len = ((0.004 * SAMPLE_RATE as f32) as usize).min(n / 4).max(1);

    // Fixed gain keeps the sign and retreat quieter than the greeting.
    // Normalizing each cue separately would amplify even the quietest brush.
    const MIX_GAIN: f32 = 0.47;

    let data_bytes = (n * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes()); // PCM fmt chunk size
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    wav.extend_from_slice(&1u16.to_le_bytes()); // Mono
    wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes()); // Byte rate
    wav.extend_from_slice(&2u16.to_le_bytes()); // Block align
    wav.extend_from_slice(&16u16.to_le_bytes()); // Bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());

    for (i, &sample) in raw.iter().enumerate() {
        let mut env = 1.0_f32;
        if i < fade_len {
            env *= i as f32 / fade_len as f32;
        }
        let rem = n - 1 - i;
        if rem < fade_len {
            env *= rem as f32 / fade_len as f32;
        }
        let scaled = (sample * MIX_GAIN * env).clamp(-0.95, 0.95);
        let pcm = (scaled * i16::MAX as f32).round() as i16;
        wav.extend_from_slice(&pcm.to_le_bytes());
    }
    wav
}

pub(super) fn wav_bytes(cue: SfxCue) -> &'static [u8] {
    static CAT_APPEAR_WAV: OnceLock<Vec<u8>> = OnceLock::new();
    static SIGN_RAISE_WAV: OnceLock<Vec<u8>> = OnceLock::new();
    static CAT_RETRACT_WAV: OnceLock<Vec<u8>> = OnceLock::new();

    match cue {
        SfxCue::CatAppear => CAT_APPEAR_WAV
            .get_or_init(|| encode_wav_pcm16(&synthesize_cat_appear()))
            .as_slice(),
        SfxCue::SignRaise => SIGN_RAISE_WAV
            .get_or_init(|| encode_wav_pcm16(&synthesize_sign_raise()))
            .as_slice(),
        SfxCue::CatRetract => CAT_RETRACT_WAV
            .get_or_init(|| encode_wav_pcm16(&synthesize_cat_retract()))
            .as_slice(),
    }
}

#[cfg(not(test))]
#[link(name = "winmm")]
extern "system" {
    fn PlaySoundW(psz_sound: *const u8, hmod: isize, fdw_sound: u32) -> i32;
}

#[cfg(not(test))]
const SND_ASYNC: u32 = 0x0001;
#[cfg(not(test))]
const SND_NODEFAULT: u32 = 0x0002;
#[cfg(not(test))]
const SND_MEMORY: u32 = 0x0004;

pub(super) fn play(cue: SfxCue) {
    #[cfg(test)]
    {
        let _ = wav_bytes(cue);
        super::tests::record_sfx(cue);
    }
    #[cfg(not(test))]
    {
        let wav = wav_bytes(cue);
        unsafe {
            let _ = PlaySoundW(wav.as_ptr(), 0, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
        }
    }
}

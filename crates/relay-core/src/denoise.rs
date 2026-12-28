//! Real-time neural voice noise suppressor for 48 kHz interleaved audio frames.
//!
//! Powered by pure-Rust RNNoise (`nnnoiseless`, 48 kHz / 10 ms neural speech-vs-noise GRU)
//! combined with rumble high-pass filtering and VAD-assisted transient/click gating to filter
//! mechanical keyboard typing, mouse clicks, desk thumps, and steady fan/AC noise.
//!
//! Designed to execute on the **controlled sender peer** by default (or optionally on the
//! controller when the user explicitly enables forced local denoise in Settings):
//! - `Off`: bit-exact zero-cost, zero-latency bypass.
//! - `Standard`: 80 Hz high-pass + RNNoise neural suppression + gentle VAD click gate (-20 dB).
//! - `Strong`: 100 Hz high-pass + RNNoise neural suppression + aggressive VAD click gate (-36 dB).

use std::{f32::consts::PI, fmt};

use nnnoiseless::DenoiseState;

const RNNOISE_FRAME_SIZE: usize = DenoiseState::FRAME_SIZE; // 480 mono samples = 10 ms @ 48 kHz
const RNNOISE_PCM_SCALE: f32 = 32_768.0;
const RNNOISE_PCM_INV_SCALE: f32 = 1.0 / 32_768.0;

/// Platform-independent denoise strength level matching `RemoteControlPacket::SetDenoiseLevel`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DenoiseMode {
    #[default]
    Off = 0,
    Standard = 1,
    Strong = 2,
}

impl DenoiseMode {
    pub const fn from_u8(raw: u8) -> Self {
        match raw {
            1 => Self::Standard,
            2 => Self::Strong,
            _ => Self::Off,
        }
    }

    pub const fn as_u8(self) -> u8 {
        self as u8
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct BiquadState {
    z1: f32,
    z2: f32,
}

#[derive(Clone, Copy, Debug)]
struct BiquadCoeffs {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl BiquadCoeffs {
    fn highpass(sample_rate_hz: f32, cutoff_hz: f32) -> Self {
        let omega = 2.0 * PI * (cutoff_hz / sample_rate_hz.max(8_000.0));
        let cos_w = omega.cos();
        let sin_w = omega.sin();
        let alpha = sin_w / (2.0 * std::f32::consts::FRAC_1_SQRT_2);
        let a0 = 1.0 + alpha;
        Self {
            b0: ((1.0 + cos_w) * 0.5) / a0,
            b1: -(1.0 + cos_w) / a0,
            b2: ((1.0 + cos_w) * 0.5) / a0,
            a1: (-2.0 * cos_w) / a0,
            a2: (1.0 - alpha) / a0,
        }
    }

    #[inline]
    fn process(&self, state: &mut BiquadState, x: f32) -> f32 {
        let y = self.b0 * x + state.z1;
        state.z1 = self.b1 * x - self.a1 * y + state.z2;
        state.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

struct NeuralEngine {
    states: Vec<Box<DenoiseState<'static>>>,
    in_buf: [[f32; RNNOISE_FRAME_SIZE]; 2],
    out_buf: [[f32; RNNOISE_FRAME_SIZE]; 2],
    scratch_out: [f32; RNNOISE_FRAME_SIZE],
    pos: usize,
    speech_onset_frames: u8,
    vad_hangover_frames: u8,
    vad_gain: f32,
}

impl NeuralEngine {
    fn new(channels: usize) -> Box<Self> {
        let ch_count = channels.clamp(1, 2);
        let mut states = Vec::with_capacity(ch_count);
        for _ in 0..ch_count {
            states.push(DenoiseState::new());
        }
        Box::new(Self {
            states,
            in_buf: [[0.0; RNNOISE_FRAME_SIZE]; 2],
            out_buf: [[0.0; RNNOISE_FRAME_SIZE]; 2],
            scratch_out: [0.0; RNNOISE_FRAME_SIZE],
            pos: 0,
            speech_onset_frames: 0,
            vad_hangover_frames: 0,
            vad_gain: 0.1,
        })
    }

    fn reset(&mut self) {
        for state in &mut self.states {
            *state = DenoiseState::new();
        }
        self.in_buf = [[0.0; RNNOISE_FRAME_SIZE]; 2];
        self.out_buf = [[0.0; RNNOISE_FRAME_SIZE]; 2];
        self.scratch_out = [0.0; RNNOISE_FRAME_SIZE];
        self.pos = 0;
        self.speech_onset_frames = 0;
        self.vad_hangover_frames = 0;
        self.vad_gain = 0.1;
    }

    fn process_block(&mut self, channels: usize, mode: DenoiseMode) {
        let (vad_open, onset_required, hangover_max, floor_gain) = match mode {
            DenoiseMode::Off => return,
            DenoiseMode::Standard => (0.42_f32, 2_u8, 16_u8, 0.08_f32),
            DenoiseMode::Strong => (0.58_f32, 3_u8, 12_u8, 0.015_f32),
        };

        let mut max_vad = 0.0_f32;
        for ch in 0..channels.min(self.states.len()) {
            let vad = self.states[ch].process_frame(&mut self.scratch_out, &self.in_buf[ch]);
            if vad > max_vad {
                max_vad = vad;
            }
            for i in 0..RNNOISE_FRAME_SIZE {
                self.out_buf[ch][i] = self.scratch_out[i] * RNNOISE_PCM_INV_SCALE;
            }
        }

        // VAD-assisted transient/click gate with multi-frame speech onset confirmation:
        // Mechanical keyboard clacks and mouse clicks are 1-15 ms broadband impulses (1 frame),
        // whereas human speech sustains neural VAD across multiple consecutive 10 ms frames.
        // Requiring `onset_required` consecutive speech frames prevents single-frame clicks
        // from falsely opening the gate, while hangover preserves word endings cleanly.
        let target_gain = if max_vad >= vad_open {
            self.speech_onset_frames = self.speech_onset_frames.saturating_add(1);
            if self.vad_hangover_frames > 0 || self.speech_onset_frames >= onset_required {
                self.vad_hangover_frames = hangover_max;
                1.0
            } else {
                // Single-frame impulse: keep suppressed until sustained speech is confirmed.
                floor_gain
            }
        } else {
            self.speech_onset_frames = 0;
            if self.vad_hangover_frames > 0 {
                self.vad_hangover_frames -= 1;
                let hold_ratio =
                    f32::from(self.vad_hangover_frames) / f32::from(hangover_max.max(1));
                floor_gain + (1.0 - floor_gain) * hold_ratio.clamp(0.0, 1.0)
            } else {
                // Gate is closed and speech onset is not yet confirmed: keep suppressed so
                // sub-threshold transient clicks cannot leak through.
                floor_gain
            }
        };

        let start_gain = self.vad_gain;
        let inv_len = 1.0 / RNNOISE_FRAME_SIZE as f32;
        for i in 0..RNNOISE_FRAME_SIZE {
            let g = start_gain + (target_gain - start_gain) * ((i + 1) as f32 * inv_len);
            for ch in 0..channels.min(2) {
                self.out_buf[ch][i] = (self.out_buf[ch][i] * g).clamp(-1.0, 1.0);
            }
        }
        self.vad_gain = target_gain;
    }
}

/// Real-time neural voice noise suppressor (zero heap allocations in steady-state processing).
pub struct VoiceDenoiser {
    sample_rate_hz: f32,
    channels: usize,
    mode: DenoiseMode,
    hp_coeffs: BiquadCoeffs,
    hp_states: [BiquadState; 2],
    neural: Option<Box<NeuralEngine>>,
}

impl fmt::Debug for VoiceDenoiser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VoiceDenoiser")
            .field("sample_rate_hz", &self.sample_rate_hz)
            .field("channels", &self.channels)
            .field("mode", &self.mode)
            .field("neural_initialized", &self.neural.is_some())
            .finish()
    }
}

impl VoiceDenoiser {
    pub fn new(sample_rate_hz: u32, channels: u8) -> Self {
        let sr = sample_rate_hz.max(8_000) as f32;
        Self {
            sample_rate_hz: sr,
            channels: usize::from(channels.clamp(1, 2)),
            mode: DenoiseMode::Off,
            hp_coeffs: BiquadCoeffs::highpass(sr, 80.0),
            hp_states: [BiquadState::default(); 2],
            neural: None,
        }
    }

    pub fn mode(&self) -> DenoiseMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: DenoiseMode) {
        if self.mode == mode {
            return;
        }
        let was_off = self.mode == DenoiseMode::Off;
        self.mode = mode;
        let cutoff = match mode {
            DenoiseMode::Strong => 100.0,
            DenoiseMode::Off | DenoiseMode::Standard => 80.0,
        };
        self.hp_coeffs = BiquadCoeffs::highpass(self.sample_rate_hz, cutoff);
        self.hp_states = [BiquadState::default(); 2];

        if mode == DenoiseMode::Off {
            if let Some(engine) = self.neural.as_mut() {
                engine.reset();
            }
            return;
        }

        if self.neural.is_none() {
            self.neural = Some(NeuralEngine::new(self.channels));
        } else if was_off && let Some(engine) = self.neural.as_mut() {
            engine.reset();
        }
    }

    /// Processes an interleaved PCM buffer in place (zero heap allocations once active).
    pub fn process_interleaved(&mut self, samples: &mut [f32]) {
        if self.mode == DenoiseMode::Off || samples.is_empty() {
            return;
        }
        let engine = self
            .neural
            .get_or_insert_with(|| NeuralEngine::new(self.channels));
        let ch_count = self.channels.max(1);

        for frame in samples.chunks_exact_mut(ch_count) {
            let pos = engine.pos;
            for (ch, sample) in frame.iter_mut().enumerate() {
                let hp = self.hp_coeffs.process(&mut self.hp_states[ch], *sample);
                engine.in_buf[ch][pos] = (hp * RNNOISE_PCM_SCALE).clamp(-32_768.0, 32_767.0);
                *sample = engine.out_buf[ch][pos];
            }
            engine.pos += 1;
            if engine.pos == RNNOISE_FRAME_SIZE {
                engine.process_block(ch_count, self.mode);
                engine.pos = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DenoiseMode, VoiceDenoiser};

    fn rms(samples: &[f32]) -> f32 {
        if samples.is_empty() {
            return 0.0;
        }
        let sum: f32 = samples.iter().map(|s| s * s).sum();
        (sum / samples.len() as f32).sqrt()
    }

    fn pseudo_noise(seed: &mut u32) -> f32 {
        *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let norm = ((*seed >> 8) as f32) / ((1_u32 << 24) as f32);
        norm * 2.0 - 1.0
    }

    #[test]
    fn off_mode_is_bit_exact_passthrough() {
        let mut denoiser = VoiceDenoiser::new(48_000, 2);
        let original = vec![0.12, -0.34, 0.56, -0.78, 0.01, -0.02];
        let mut buf = original.clone();
        denoiser.process_interleaved(&mut buf);
        assert_eq!(buf, original);
    }

    #[test]
    fn suppresses_stationary_noise_while_preserving_voice_harmonics() {
        let mut standard = VoiceDenoiser::new(48_000, 2);
        standard.set_mode(DenoiseMode::Standard);
        let mut strong = VoiceDenoiser::new(48_000, 2);
        strong.set_mode(DenoiseMode::Strong);

        // 500 ms of broadband stationary fan/hiss noise (~0.025 amplitude)
        let mut seed = 0x1234_5678_u32;
        let mut noise_std = Vec::with_capacity(48_000 * 2 / 2);
        for _ in 0..(48_000 / 2) {
            let s = 0.025 * pseudo_noise(&mut seed);
            noise_std.push(s);
            noise_std.push(s);
        }
        let raw_noise_rms = rms(&noise_std);
        let mut noise_strong = noise_std.clone();
        standard.process_interleaved(&mut noise_std);
        strong.process_interleaved(&mut noise_strong);

        let tail = noise_std.len() / 2;
        assert!(
            rms(&noise_std[tail..]) < raw_noise_rms * 0.25,
            "standard noise tail {} vs raw {}",
            rms(&noise_std[tail..]),
            raw_noise_rms
        );
        assert!(
            rms(&noise_strong[tail..]) <= rms(&noise_std[tail..]),
            "strong noise tail {} vs standard {}",
            rms(&noise_strong[tail..]),
            rms(&noise_std[tail..])
        );

        // 400 ms of speech-like multi-harmonic voiced vowel (160 Hz F0 + formants).
        let mut voice = Vec::with_capacity(48_000 * 2 * 4 / 10);
        for i in 0..(48_000 * 4 / 10) {
            let t = i as f32 / 48_000.0;
            let f0 = 160.0 + 18.0 * (2.0 * std::f32::consts::PI * 3.5 * t).sin();
            let s = 0.16 * (2.0 * std::f32::consts::PI * f0 * t).sin()
                + 0.12 * (2.0 * std::f32::consts::PI * f0 * 2.0 * t).sin()
                + 0.09 * (2.0 * std::f32::consts::PI * f0 * 3.0 * t).sin()
                + 0.06 * (2.0 * std::f32::consts::PI * f0 * 4.0 * t).sin()
                + 0.04 * (2.0 * std::f32::consts::PI * f0 * 5.0 * t).sin();
            voice.push(s);
            voice.push(s);
        }
        let raw_voice_rms = rms(&voice);
        standard.process_interleaved(&mut voice);
        let voice_tail = voice.len() / 2;
        assert!(
            rms(&voice[voice_tail..]) > raw_voice_rms * 0.55,
            "voice tail {} vs raw {}",
            rms(&voice[voice_tail..]),
            raw_voice_rms
        );
    }

    #[test]
    fn suppresses_keyboard_and_mouse_click_transients() {
        let mut standard = VoiceDenoiser::new(48_000, 2);
        standard.set_mode(DenoiseMode::Standard);
        let mut strong = VoiceDenoiser::new(48_000, 2);
        strong.set_mode(DenoiseMode::Strong);

        // 600 ms with 6 sharp mechanical-keyboard / mouse-click impulses (every 80 ms, ~5 ms decay)
        let total_frames = 48_000 * 6 / 10;
        let mut seed = 0xCAFE_BABE_u32;
        let mut clicks_std = Vec::with_capacity(total_frames * 2);
        for i in 0..total_frames {
            let phase = i % 3_840; // every 80 ms
            let s = if phase < 240 {
                // Sharp broadband impulse with fast exponential decay
                let decay = (-(phase as f32) / 48.0).exp();
                0.65 * decay * pseudo_noise(&mut seed)
            } else {
                0.002 * pseudo_noise(&mut seed)
            };
            clicks_std.push(s);
            clicks_std.push(s);
        }
        let raw_rms = rms(&clicks_std[clicks_std.len() / 3..]);
        let mut clicks_strong = clicks_std.clone();
        standard.process_interleaved(&mut clicks_std);
        strong.process_interleaved(&mut clicks_strong);

        let eval_start = clicks_std.len() / 3;
        let std_rms = rms(&clicks_std[eval_start..]);
        let strong_rms = rms(&clicks_strong[eval_start..]);
        assert!(
            std_rms < raw_rms * 0.20,
            "standard click rms {std_rms} should be < 20% of raw {raw_rms}"
        );
        assert!(
            strong_rms < raw_rms * 0.08,
            "strong click rms {strong_rms} should be < 8% of raw {raw_rms}"
        );
    }
}

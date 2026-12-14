//! Zero-allocation real-time voice noise suppressor for 48 kHz interleaved audio frames.
//!
//! Designed to execute on the **controlled sender peer** by default (or optionally on the
//! controller when the user explicitly enables forced local denoise in Settings):
//! - `Off`: bit-exact zero-cost bypass.
//! - `Standard`: 80 Hz rumble/hum high-pass + adaptive noise-floor soft downward expander (-18 dB floor).
//! - `Strong`: 100 Hz high-pass + tighter adaptive downward expander (-30 dB floor).

use std::f32::consts::PI;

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

/// Lock-free, zero-allocation real-time voice noise suppressor.
#[derive(Clone, Debug)]
pub struct VoiceDenoiser {
    sample_rate_hz: f32,
    channels: usize,
    mode: DenoiseMode,
    hp_coeffs: BiquadCoeffs,
    hp_states: [BiquadState; 2],
    env_rms: f32,
    noise_floor: f32,
    gain_smooth: f32,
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
            env_rms: 0.0,
            noise_floor: 0.008,
            gain_smooth: 1.0,
        }
    }

    pub fn mode(&self) -> DenoiseMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: DenoiseMode) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        let cutoff = match mode {
            DenoiseMode::Strong => 100.0,
            DenoiseMode::Off | DenoiseMode::Standard => 80.0,
        };
        self.hp_coeffs = BiquadCoeffs::highpass(self.sample_rate_hz, cutoff);
        self.hp_states = [BiquadState::default(); 2];
        self.gain_smooth = 1.0;
    }

    /// Processes an interleaved PCM buffer in place with zero heap allocations.
    pub fn process_interleaved(&mut self, samples: &mut [f32]) {
        if self.mode == DenoiseMode::Off || samples.is_empty() {
            return;
        }

        let (floor_gain, snr_open_ratio, snr_close_ratio, attack_ms, release_ms) = match self.mode {
            DenoiseMode::Off => return,
            DenoiseMode::Standard => (0.125_f32, 3.2_f32, 1.35_f32, 3.0_f32, 80.0_f32),
            DenoiseMode::Strong => (0.032_f32, 4.2_f32, 1.65_f32, 2.5_f32, 55.0_f32),
        };

        let ch_count = self.channels.max(1);
        let attack_coeff = (-1.0 / (self.sample_rate_hz * (attack_ms / 1000.0))).exp();
        let release_coeff = (-1.0 / (self.sample_rate_hz * (release_ms / 1000.0))).exp();
        let env_fast = (-1.0 / (self.sample_rate_hz * 0.006)).exp();
        let floor_rise = (-1.0 / (self.sample_rate_hz * 1.8)).exp();
        let floor_fall = (-1.0 / (self.sample_rate_hz * 0.12)).exp();

        for frame in samples.chunks_exact_mut(ch_count) {
            // 1. High-pass filter each channel to remove rumble, desk thumps, and DC hum.
            let mut energy = 0.0_f32;
            for (ch, sample) in frame.iter_mut().enumerate() {
                let filtered = self.hp_coeffs.process(&mut self.hp_states[ch], *sample);
                *sample = filtered;
                energy += filtered * filtered;
            }
            let frame_rms = (energy / ch_count as f32).sqrt();

            // 2. Fast RMS envelope + slow adaptive stationary noise-floor tracker.
            self.env_rms = env_fast * self.env_rms + (1.0 - env_fast) * frame_rms;
            if self.env_rms < self.noise_floor {
                self.noise_floor =
                    floor_fall * self.noise_floor + (1.0 - floor_fall) * self.env_rms;
            } else {
                // Only adapt upward when signal looks stationary / near the floor (avoid tracking speech).
                let capped = self.env_rms.min(self.noise_floor * 2.0 + 0.002);
                self.noise_floor = floor_rise * self.noise_floor + (1.0 - floor_rise) * capped;
            }
            let floor_ref = self.noise_floor.clamp(0.0005, 0.045);

            // 3. Soft-knee downward expander gain based on instantaneous SNR.
            let snr = self.env_rms / floor_ref;
            let target_gain = if snr >= snr_open_ratio {
                1.0
            } else if snr <= snr_close_ratio {
                floor_gain
            } else {
                let t = (snr - snr_close_ratio) / (snr_open_ratio - snr_close_ratio);
                let smooth_t = t * t * (3.0 - 2.0 * t);
                floor_gain + (1.0 - floor_gain) * smooth_t
            };

            let coeff = if target_gain > self.gain_smooth {
                attack_coeff
            } else {
                release_coeff
            };
            self.gain_smooth = coeff * self.gain_smooth + (1.0 - coeff) * target_gain;

            for sample in frame.iter_mut() {
                *sample = (*sample * self.gain_smooth).clamp(-1.0, 1.0);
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

    #[test]
    fn off_mode_is_bit_exact_passthrough() {
        let mut denoiser = VoiceDenoiser::new(48_000, 2);
        let original = vec![0.12, -0.34, 0.56, -0.78, 0.01, -0.02];
        let mut buf = original.clone();
        denoiser.process_interleaved(&mut buf);
        assert_eq!(buf, original);
    }

    #[test]
    fn suppresses_stationary_noise_while_preserving_voice_band() {
        let mut standard = VoiceDenoiser::new(48_000, 2);
        standard.set_mode(DenoiseMode::Standard);
        let mut strong = VoiceDenoiser::new(48_000, 2);
        strong.set_mode(DenoiseMode::Strong);

        // 400 ms of low-level stationary hum/noise (~0.01 amplitude)
        let mut noise_std = Vec::with_capacity(48_000 * 2 * 4 / 10);
        for i in 0..(48_000 * 4 / 10) {
            let s = 0.01 * ((i as f32 * 0.13).sin() * 0.6 + (i as f32 * 0.37).cos() * 0.4);
            noise_std.push(s);
            noise_std.push(s);
        }
        let raw_noise_rms = rms(&noise_std);
        let mut noise_strong = noise_std.clone();
        standard.process_interleaved(&mut noise_std);
        strong.process_interleaved(&mut noise_strong);

        let tail = noise_std.len() / 2;
        assert!(rms(&noise_std[tail..]) < raw_noise_rms * 0.35);
        assert!(rms(&noise_strong[tail..]) < rms(&noise_std[tail..]));

        // 150 ms of 440 Hz vocal-level sine (0.35 amplitude) should pass cleanly.
        let mut voice = Vec::with_capacity(48_000 * 2 * 15 / 100);
        for i in 0..(48_000 * 15 / 100) {
            let s = 0.35 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 48_000.0).sin();
            voice.push(s);
            voice.push(s);
        }
        let raw_voice_rms = rms(&voice);
        standard.process_interleaved(&mut voice);
        let voice_tail = voice.len() / 2;
        assert!(rms(&voice[voice_tail..]) > raw_voice_rms * 0.88);
    }
}

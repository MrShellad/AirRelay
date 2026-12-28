//! Platform-independent audio frame model, bounded jitter buffer, level metering, and ports.
//!
//! Enforces AirRelay real-time audio invariants:
//! - Bounded queues drop the oldest frames when full instead of accumulating latency.
//! - Unmeasured telemetry values are `None`, never fabricated zeroes.

use std::{collections::BTreeMap, net::SocketAddr};

use relay_protocol::media::AudioCodec;

/// Target audio source for Windows loopback capture.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum AudioCaptureTarget {
    /// Captures all system output audio while excluding AirRelay itself (prevents feedback).
    #[default]
    SystemExcludingSelf,
    /// Captures only the specified application and its child process tree.
    Application { pid: u32, app_name: String },
}

impl AudioCaptureTarget {
    pub fn display_label(&self) -> String {
        match self {
            Self::SystemExcludingSelf => "系统声音（已排除自身）".into(),
            Self::Application { app_name, .. } => app_name.clone(),
        }
    }
}

/// Semantic category of a whitelisted audio-producing application.
/// Icon and color mapping live strictly in the UI layer.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum AudioAppCategory {
    Music,
    Browser,
    Video,
    Communication,
    Creative,
}

impl AudioAppCategory {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Music => "音乐",
            Self::Browser => "浏览器",
            Self::Video => "影音",
            Self::Communication => "语音",
            Self::Creative => "创作",
        }
    }
}

/// A selectable whitelisted running application on the local host.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AudioProcessEntry {
    pub pid: u32,
    pub app_name: String,
    pub exe_name: String,
    pub category: AudioAppCategory,
    /// Optional PNG-encoded native application icon extracted by the platform adapter.
    pub icon_png: Option<Vec<u8>>,
}

/// A local audio render endpoint (speaker, headphones, or existing virtual audio cable).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AudioOutputDeviceEntry {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub is_virtual: bool,
}

/// Decoded interleaved floating-point PCM audio frame (`-1.0..=1.0`).
#[derive(Clone, Debug)]
pub struct AudioFrame {
    pub sequence: u32,
    pub capture_timestamp_us: u64,
    pub sample_rate_hz: u32,
    pub channels: u8,
    pub samples: Vec<f32>,
}

/// Real-time audio stream telemetry using canonical metric names and units.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AudioMetrics {
    pub latency_ms: Option<u32>,
    pub bitrate_bps: Option<u64>,
    pub packet_loss_ratio: Option<f32>,
    pub buffer_depth_ms: Option<u32>,
    pub packets_sent: u64,
    pub packets_received: u64,
    pub packets_dropped: u64,
}

/// Live connection state of an audio transport link (M1 auto-reconnect & unpaired gate).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AudioConnectionStatus {
    #[default]
    Idle,
    Connecting,
    Connected {
        codec: AudioCodec,
    },
    Reconnecting {
        attempt: u32,
    },
    RejectedUnpaired,
}

/// Rate-limited telemetry update emitted from the audio transport toward the UI projection.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioTelemetryUpdate {
    pub peer_addr: SocketAddr,
    pub peer_device_id: Option<String>,
    pub is_incoming: bool,
    pub status: AudioConnectionStatus,
    pub level_l: f32,
    pub level_r: f32,
    pub metrics: AudioMetrics,
}

/// Computes normalized stereo peak/RMS display levels (`0.0..=1.0`) from interleaved PCM samples.
pub fn compute_stereo_levels(samples: &[f32], channels: u8) -> (f32, f32) {
    if samples.is_empty() || channels == 0 {
        return (0.0, 0.0);
    }
    if channels == 1 {
        let mut peak = 0.0f32;
        for &s in samples {
            peak = peak.max(s.abs());
        }
        let clamped = peak.clamp(0.0, 1.0);
        return (clamped, clamped);
    }

    let stride = usize::from(channels);
    let mut peak_l = 0.0f32;
    let mut peak_r = 0.0f32;
    for frame in samples.chunks_exact(stride) {
        peak_l = peak_l.max(frame[0].abs());
        peak_r = peak_r.max(frame[1].abs());
    }
    (peak_l.clamp(0.0, 1.0), peak_r.clamp(0.0, 1.0))
}

/// Minimum dBFS floor mapped to `0.0` on perceptual audio level meters.
pub const METER_FLOOR_DB: f32 = -54.0;

/// Maps a linear PCM peak amplitude (`0.0..=1.0+`) to a perceptual dBFS meter ratio (`0.0..=1.0`).
///
/// Using a logarithmic dBFS curve (`-54 dBFS..=0 dBFS`) matches standard DAW/OBS VU metering so
/// typical desktop music playback (`-24 dBFS` to `-12 dBFS`) visibly animates the mid/upper range
/// instead of hovering near the bottom of the bar.
pub fn linear_level_to_meter_ratio(linear_peak: f32) -> f32 {
    if !linear_peak.is_finite() || linear_peak <= 0.0 {
        return 0.0;
    }
    let db = 20.0 * linear_peak.log10();
    ((db - METER_FLOOR_DB) / -METER_FLOOR_DB).clamp(0.0, 1.0)
}

/// Applies master bus gain, mute, and optional soft-knee peak limiting (`<= 0.98`) in place.
/// Pure lock-free DSP suitable for real-time audio mixing threads.
pub fn apply_master_bus_dsp(samples: &mut [f32], gain: f32, muted: bool, limiter_enabled: bool) {
    if muted || gain <= 0.0 {
        samples.fill(0.0);
        return;
    }

    let safe_gain = gain.clamp(0.0, 2.0);
    const KNEE: f32 = 0.85;
    const HEADROOM: f32 = 0.13;

    for sample in samples.iter_mut() {
        let boosted = *sample * safe_gain;
        *sample = if limiter_enabled {
            let abs = boosted.abs();
            if abs > KNEE {
                boosted.signum() * (KNEE + HEADROOM * ((abs - KNEE) / HEADROOM).tanh())
            } else {
                boosted
            }
        } else {
            boosted.clamp(-1.0, 1.0)
        };
    }
}

/// Bounded sequence-ordered jitter buffer that drops expired/oldest frames on overflow.
pub struct AudioJitterBuffer {
    max_frames: usize,
    frames: BTreeMap<u32, AudioFrame>,
    first_seq: Option<u32>,
    highest_seq: u32,
    next_play_seq: Option<u32>,
    packets_received: u64,
    packets_dropped: u64,
}

impl AudioJitterBuffer {
    pub fn new(max_frames: usize) -> Self {
        Self {
            max_frames: max_frames.max(2),
            frames: BTreeMap::new(),
            first_seq: None,
            highest_seq: 0,
            next_play_seq: None,
            packets_received: 0,
            packets_dropped: 0,
        }
    }

    pub fn push(&mut self, frame: AudioFrame) {
        let seq = frame.sequence;
        if let Some(next_seq) = self.next_play_seq
            && seq < next_seq
        {
            self.packets_dropped += 1;
            return;
        }
        if self.first_seq.is_none() {
            self.first_seq = Some(seq);
            self.highest_seq = seq;
        } else {
            if seq < self.first_seq.unwrap_or(seq) {
                self.first_seq = Some(seq);
            }
            if seq > self.highest_seq {
                self.highest_seq = seq;
            }
        }

        if self.frames.contains_key(&seq) {
            return;
        }

        self.packets_received += 1;
        if self.frames.len() >= self.max_frames
            && let Some((&oldest_seq, _)) = self.frames.first_key_value()
        {
            self.frames.remove(&oldest_seq);
            self.packets_dropped += 1;
            self.next_play_seq = Some(oldest_seq.saturating_add(1));
        }

        self.frames.insert(seq, frame);
    }

    pub fn pop_next(&mut self) -> Option<AudioFrame> {
        let (&seq, _) = self.frames.first_key_value()?;
        let frame = self.frames.remove(&seq)?;
        self.next_play_seq = Some(seq.saturating_add(1));
        Some(frame)
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    pub fn buffer_depth_ms(&self, frame_duration_ms: u16) -> u32 {
        u32::try_from(self.frames.len())
            .unwrap_or(u32::MAX)
            .saturating_mul(u32::from(frame_duration_ms))
    }

    pub fn packets_received(&self) -> u64 {
        self.packets_received
    }

    pub fn packets_dropped(&self) -> u64 {
        self.packets_dropped
    }

    pub fn packet_loss_ratio(&self) -> Option<f32> {
        let first = self.first_seq?;
        let expected = u64::from(self.highest_seq.saturating_sub(first)) + 1;
        if expected == 0 {
            return None;
        }
        let lost = expected.saturating_sub(self.packets_received);
        Some((lost as f32 / expected as f32).clamp(0.0, 1.0))
    }
}

/// Core-defined non-blocking audio playback port implemented by platform adapters (e.g. WASAPI).
pub trait AudioPlaybackSink: Send + Sync {
    /// Pushes interleaved 48 kHz stereo `f32` samples into the lock-free playback ring buffer.
    /// Returns `false` if samples had to be dropped because the buffer was full.
    fn push_interleaved_stereo(&self, samples: &[f32]) -> bool;

    /// Pushes interleaved 48 kHz stereo `f32` samples tagged with the remote sender's `device_id`
    /// so multi-device receivers can mix multiple concurrent remote peers without contention.
    fn push_peer_interleaved_stereo(&self, _peer_device_id: &str, samples: &[f32]) -> bool {
        self.push_interleaved_stereo(samples)
    }

    /// Updates playback gain (`0.0..=2.0`) atomically without locking audio callbacks.
    fn set_gain(&self, gain: f32);

    /// Toggles playback mute atomically without locking audio callbacks.
    fn set_muted(&self, muted: bool);
}

/// Sample rate (Hz) used for built-in acoustic Pulse Ping latency calibration.
pub const ACOUSTIC_PING_SAMPLE_RATE_HZ: u32 = 48_000;
/// Length of the 20 ms linear-chirp acoustic probe (`960` mono samples at 48 kHz).
pub const ACOUSTIC_PING_CHIRP_SAMPLES: usize = 960;

/// Result of a built-in acoustic Pulse Ping end-to-end latency measurement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AcousticPingResult {
    /// Measured physical end-to-end latency in milliseconds (capture + network + playback).
    pub latency_ms: f32,
    /// Normalized cross-correlation confidence (`0.0..=1.0`).
    pub confidence: f32,
}

/// Generates a 20 ms Hann-windowed 1200 Hz → 3600 Hz linear chirp (`48 kHz` mono)
/// optimized for speaker-to-microphone round-trip latency calibration in noisy rooms.
pub fn generate_acoustic_ping_chirp() -> Vec<f32> {
    use std::f32::consts::TAU;

    let n = ACOUSTIC_PING_CHIRP_SAMPLES;
    let fs = ACOUSTIC_PING_SAMPLE_RATE_HZ as f32;
    let duration_s = n as f32 / fs;
    let f0 = 1_200.0f32;
    let f1 = 3_600.0f32;
    let k = (f1 - f0) / duration_s;

    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / fs;
        let phase = TAU * (f0 * t + 0.5 * k * t * t);
        let hann = 0.5 * (1.0 - (TAU * i as f32 / (n - 1) as f32).cos());
        out.push(phase.sin() * hann * 0.65);
    }
    out
}

/// Detects the echoed acoustic ping chirp inside a 48 kHz mono microphone recording using
/// two-pass polarity-invariant normalized cross-correlation (NCC).
pub fn detect_acoustic_ping_latency(
    recording_mono: &[f32],
    emit_sample_offset: usize,
    min_latency_ms: u32,
    max_latency_ms: u32,
) -> Option<AcousticPingResult> {
    let tmpl = generate_acoustic_ping_chirp();
    let tmpl_len = tmpl.len();
    if recording_mono.len() < emit_sample_offset.saturating_add(tmpl_len) {
        return None;
    }

    let samples_per_ms = (ACOUSTIC_PING_SAMPLE_RATE_HZ / 1000) as usize;
    let start_idx = emit_sample_offset.saturating_add(min_latency_ms as usize * samples_per_ms);
    let max_valid_start = recording_mono.len() - tmpl_len;
    let end_idx = emit_sample_offset
        .saturating_add(max_latency_ms as usize * samples_per_ms)
        .min(max_valid_start);
    if start_idx > end_idx {
        return None;
    }

    let tmpl_energy: f32 = tmpl.iter().map(|&v| v * v).sum();
    if tmpl_energy <= 1e-6 {
        return None;
    }

    let score_at = |offset: usize| -> f32 {
        let slice = &recording_mono[offset..offset + tmpl_len];
        let mut dot = 0.0f32;
        let mut win_energy = 0.0f32;
        for (&x, &t) in slice.iter().zip(tmpl.iter()) {
            dot += x * t;
            win_energy += x * x;
        }
        // Reject near-silent windows so room noise floor cannot produce a false high correlation.
        if win_energy < 1e-4 {
            return 0.0;
        }
        (dot.abs() / (tmpl_energy * win_energy).sqrt()).clamp(0.0, 1.0)
    };

    // Pass 1: coarse 4-sample (~0.083 ms) stride scan.
    let mut best_coarse_idx = start_idx;
    let mut best_coarse_score = 0.0f32;
    let mut idx = start_idx;
    while idx <= end_idx {
        let s = score_at(idx);
        if s > best_coarse_score {
            best_coarse_score = s;
            best_coarse_idx = idx;
        }
        idx += 4;
    }

    // Pass 2: exact 1-sample (~0.02 ms) refinement around the coarse peak.
    let refine_start = best_coarse_idx.saturating_sub(8).max(start_idx);
    let refine_end = best_coarse_idx.saturating_add(8).min(end_idx);
    let mut best_idx = best_coarse_idx;
    let mut best_score = best_coarse_score;
    for pos in refine_start..=refine_end {
        let s = score_at(pos);
        if s > best_score {
            best_score = s;
            best_idx = pos;
        }
    }

    const MIN_CONFIDENCE: f32 = 0.30;
    if best_score < MIN_CONFIDENCE {
        return None;
    }

    let latency_samples = best_idx.saturating_sub(emit_sample_offset);
    Some(AcousticPingResult {
        latency_ms: latency_samples as f32 / samples_per_ms as f32,
        confidence: best_score,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        ACOUSTIC_PING_CHIRP_SAMPLES, AudioFrame, AudioJitterBuffer, apply_master_bus_dsp,
        compute_stereo_levels, detect_acoustic_ping_latency, generate_acoustic_ping_chirp,
        linear_level_to_meter_ratio,
    };

    fn frame(seq: u32) -> AudioFrame {
        AudioFrame {
            sequence: seq,
            capture_timestamp_us: u64::from(seq) * 5_000,
            sample_rate_hz: 48_000,
            channels: 2,
            samples: vec![0.25, -0.5, 0.75, -0.25],
        }
    }

    #[test]
    fn jitter_buffer_orders_frames_and_drops_oldest_on_overflow() {
        let mut jb = AudioJitterBuffer::new(3);
        jb.push(frame(2));
        jb.push(frame(0));
        jb.push(frame(1));
        assert_eq!(jb.len(), 3);
        assert_eq!(jb.buffer_depth_ms(5), 15);

        // Overflow drops oldest (seq 0) to keep latency bounded.
        jb.push(frame(3));
        assert_eq!(jb.len(), 3);
        assert_eq!(jb.packets_dropped(), 1);
        assert_eq!(jb.pop_next().unwrap().sequence, 1);
        assert_eq!(jb.pop_next().unwrap().sequence, 2);
        assert_eq!(jb.pop_next().unwrap().sequence, 3);
        assert!(jb.is_empty());
    }

    #[test]
    fn stereo_levels_measure_left_and_right_peaks() {
        let (l, r) = compute_stereo_levels(&[0.2, -0.8, 0.5, 0.1], 2);
        assert!((l - 0.5).abs() < 1e-5);
        assert!((r - 0.8).abs() < 1e-5);
        assert_eq!(compute_stereo_levels(&[], 2), (0.0, 0.0));
    }

    #[test]
    fn master_bus_dsp_mutes_scales_and_soft_limits_peaks() {
        let mut muted = [0.5f32, -0.5];
        apply_master_bus_dsp(&mut muted, 1.0, true, true);
        assert_eq!(muted, [0.0, 0.0]);

        let mut hot = [0.4f32, 0.7, -2.5];
        apply_master_bus_dsp(&mut hot, 1.5, false, true);
        assert!((hot[0] - 0.6).abs() < 1e-5);
        assert!(hot[1] > 0.85 && hot[1] < 0.98);
        assert!(hot[2] < -0.85 && hot[2] >= -0.981);

        let mut hard = [1.2f32, -1.5];
        apply_master_bus_dsp(&mut hard, 1.0, false, false);
        assert_eq!(hard, [1.0, -1.0]);
    }

    #[test]
    fn linear_level_maps_to_perceptual_dbfs_meter_ratio() {
        assert_eq!(linear_level_to_meter_ratio(0.0), 0.0);
        assert_eq!(linear_level_to_meter_ratio(-0.5), 0.0);
        assert_eq!(linear_level_to_meter_ratio(0.001), 0.0);
        // -24 dBFS (~0.063 linear) should animate around mid-scale (~55%).
        let mid = linear_level_to_meter_ratio(0.063);
        assert!(mid > 0.50 && mid < 0.62, "unexpected mid ratio: {mid}");
        // -6 dBFS (~0.501 linear) should sit near ~89%.
        let hot = linear_level_to_meter_ratio(0.5);
        assert!(hot > 0.85 && hot < 0.92, "unexpected hot ratio: {hot}");
        assert_eq!(linear_level_to_meter_ratio(1.0), 1.0);
        assert_eq!(linear_level_to_meter_ratio(1.5), 1.0);
    }

    #[test]
    fn acoustic_ping_detects_delayed_inverted_chirp_with_sub_ms_accuracy() {
        let chirp = generate_acoustic_ping_chirp();
        assert_eq!(chirp.len(), ACOUSTIC_PING_CHIRP_SAMPLES);

        let emit_offset = 1_440usize; // 30 ms pre-roll
        let true_delay_samples = 3_000usize; // 62.5 ms at 48 kHz
        let mut rec = vec![0.0f32; emit_offset + true_delay_samples + chirp.len() + 4_800];
        // Add deterministic low-level background noise.
        let mut seed = 0x1234_5678u32;
        for sample in &mut rec {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let n = ((seed >> 16) as f32 / 65535.0) * 2.0 - 1.0;
            *sample = n * 0.015;
        }
        // Inject attenuated, phase-inverted echo at 62.5 ms.
        for (i, &c) in chirp.iter().enumerate() {
            rec[emit_offset + true_delay_samples + i] += -0.35 * c;
        }

        let result = detect_acoustic_ping_latency(&rec, emit_offset, 12, 600)
            .expect("should detect echoed chirp");
        assert!(
            (result.latency_ms - 62.5).abs() < 0.2,
            "expected ~62.5 ms, got {} ms",
            result.latency_ms
        );
        assert!(
            result.confidence > 0.75,
            "expected high confidence, got {}",
            result.confidence
        );

        // Pure low-level noise without chirp must return None.
        let silent_noise = vec![0.002f32; 24_000];
        assert!(detect_acoustic_ping_latency(&silent_noise, 480, 12, 600).is_none());
    }
}

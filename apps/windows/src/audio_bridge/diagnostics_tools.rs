//! Standalone audio diagnostics: 440 Hz reference test tone and acoustic Pulse Ping calibration.

use std::{
    f32::consts::TAU,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use relay_core::audio::{
    AudioPlaybackSink, detect_acoustic_ping_latency, generate_acoustic_ping_chirp,
};
use relay_protocol::media::PCM_SAMPLES_PER_CHANNEL;
use relay_windows::record_default_mic_for_ping;

use crate::view_model::{LatencyPingStatus, MediaUiState};

use super::{AudioBridge, FRAME_SAMPLES_INTERLEAVED};

impl AudioBridge {
    /// Starts a one-shot acoustic Pulse Ping measurement (~0.8 s) on a background thread:
    /// opens the default Windows microphone briefly, injects a 20 ms 1.2-3.6 kHz chirp into
    /// the outbound remote audio stream only, and detects the echoed arrival via NCC.
    pub fn start_latency_ping(&mut self, ui: &mut MediaUiState) {
        if matches!(ui.latency_ping_status, LatencyPingStatus::Running) {
            return;
        }
        if self.sending_targets.is_empty() {
            ui.latency_ping_status =
                LatencyPingStatus::Failed("请先向远端设备推流，再点击延迟校对".into());
            return;
        }

        ui.latency_ping_status = LatencyPingStatus::Running;
        let mixer_active = Arc::clone(&self.mixer_active);
        let ping_trigger = Arc::clone(&self.ping_trigger);
        let quic_tx_slots = Arc::clone(&self.quic_tx_slots);
        let result_slot = Arc::clone(&self.ping_result_slot);

        let _ = thread::Builder::new()
            .name("airrelay-latency-ping".into())
            .spawn(move || {
                let recording =
                    record_default_mic_for_ping(Duration::from_millis(680), move || {
                        if mixer_active.load(Ordering::Acquire) {
                            ping_trigger.store(true, Ordering::Release);
                        } else if let Ok(guard) = quic_tx_slots.lock() {
                            let chirp = generate_acoustic_ping_chirp();
                            for chunk in chirp.chunks(PCM_SAMPLES_PER_CHANNEL) {
                                let mut stereo = vec![0.0f32; FRAME_SAMPLES_INTERLEAVED];
                                for (i, &s) in chunk.iter().enumerate() {
                                    stereo[i * 2] = s;
                                    stereo[i * 2 + 1] = s;
                                }
                                for (_, _, tx) in guard.iter() {
                                    let _ = tx.try_send(stereo.clone());
                                }
                            }
                        }
                    });

                let status = match recording {
                    Ok(rec) => match detect_acoustic_ping_latency(
                        &rec.samples_mono,
                        rec.emit_sample_offset,
                        12,
                        600,
                    ) {
                        Some(res) => LatencyPingStatus::Measured {
                            latency_ms: res.latency_ms,
                            confidence: res.confidence,
                        },
                        None => LatencyPingStatus::Failed(
                            "未检测到远端回声，请调大远端扬声器音量并靠近麦克风重试".into(),
                        ),
                    },
                    Err(err) => LatencyPingStatus::Failed(err.to_string()),
                };

                if let Ok(mut guard) = result_slot.lock() {
                    *guard = Some(status);
                }
            });
    }

    /// Toggles a clean 440 Hz stereo sine wave:
    /// - When the live mixer is running, sums cleanly inside the mixer's single 1.0x clock (never 2x!).
    /// - When no apps are being captured, runs a standalone 1.0x clock generator directly into output sinks.
    pub fn toggle_test_tone(&mut self, ui: &mut MediaUiState) {
        if self.test_tone_enabled.load(Ordering::Acquire) {
            self.test_tone_enabled.store(false, Ordering::Release);
            if let Some(stop) = self.standalone_tone_stop.take() {
                stop.store(true, Ordering::Release);
            }
            ui.test_tone_active = false;
            return;
        }
        let has_sink = self
            .master_sinks_slot
            .lock()
            .map(|l| !l.is_empty())
            .unwrap_or(false);
        if !has_sink {
            ui.audio_error = Some("请先在右侧「混音输出」选择一个输出设备再开启测试音".into());
            ui.test_tone_active = false;
            return;
        }
        self.test_tone_enabled.store(true, Ordering::Release);
        ui.test_tone_active = true;
        ui.audio_error = None;
        if self.active_mixer.is_none() {
            self.spawn_standalone_test_tone();
        }
    }

    pub(super) fn spawn_standalone_test_tone(&mut self) {
        if let Some(prev) = self.standalone_tone_stop.take() {
            prev.store(true, Ordering::Release);
        }
        let stop = Arc::new(AtomicBool::new(false));
        let stop_worker = Arc::clone(&stop);
        let sinks = Arc::clone(&self.master_sinks_slot);
        let _ = thread::Builder::new()
            .name("airrelay-test-tone".into())
            .spawn(move || {
                let mut phase = 0.0f32;
                let step = TAU * 440.0 / 48_000.0;
                let chunk_frames = 480usize;
                let mut buf = vec![0.0f32; chunk_frames * 2];
                let mut next_tick = Instant::now();
                while !stop_worker.load(Ordering::Acquire) {
                    let now = Instant::now();
                    while next_tick <= now && !stop_worker.load(Ordering::Acquire) {
                        for i in 0..chunk_frames {
                            let s = phase.sin() * 0.22;
                            phase = (phase + step) % TAU;
                            buf[i * 2] = s;
                            buf[i * 2 + 1] = s;
                        }
                        if let Ok(guard) = sinks.try_lock() {
                            for (_, sink) in guard.iter() {
                                sink.push_interleaved_stereo(&buf);
                            }
                        }
                        next_tick += Duration::from_millis(10);
                    }
                    thread::sleep(Duration::from_millis(5));
                }
            });
        self.standalone_tone_stop = Some(stop);
    }
}

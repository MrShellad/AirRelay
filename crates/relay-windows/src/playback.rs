//! Windows WASAPI low-latency audio playback adapter implementing `AudioPlaybackSink`.
//!
//! Uses a lock-free `rtrb` ring buffer between incoming decoded audio frames and the
//! dedicated WASAPI render thread so the render thread never locks, allocates, or blocks.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
};

use relay_core::audio::{AudioOutputDeviceEntry, AudioPlaybackSink};
use relay_protocol::media::{DEFAULT_CHANNELS, DEFAULT_SAMPLE_RATE_HZ};
use rtrb::{Consumer, Producer, RingBuffer};
use wasapi::{
    DeviceCollection, Direction, SampleType, StreamMode, WaveFormat, get_default_device,
    initialize_mta,
};

use crate::capture::WindowsAudioError;

/// Lock-free ring buffer capacity: ~250 ms of 48 kHz stereo `f32` samples.
const PLAYBACK_RING_SAMPLES: usize =
    (DEFAULT_SAMPLE_RATE_HZ as usize * DEFAULT_CHANNELS as usize * 250) / 1000;
/// 20 ms default pre-buffer hysteresis to absorb scheduler bursts without underrun crackle.
const PREBUFFER_SAMPLES: usize =
    (DEFAULT_SAMPLE_RATE_HZ as usize * DEFAULT_CHANNELS as usize * 20) / 1000;
/// Sustained empty-sample threshold (~5 ms) before re-engaging pre-buffer hysteresis.
const UNDERRUN_REBUFFER_SAMPLES: usize =
    (DEFAULT_SAMPLE_RATE_HZ as usize * DEFAULT_CHANNELS as usize * 5) / 1000;
/// High-water ceiling (~80 ms) to absorb tiny USB DAC crystal clock drift without overflowing.
const HIGH_WATER_TRIM_SAMPLES: usize =
    (DEFAULT_SAMPLE_RATE_HZ as usize * DEFAULT_CHANNELS as usize * 80) / 1000;
/// Target steady-state level (~30 ms) after a high-water drift trim.
const DRIFT_TARGET_SAMPLES: usize =
    (DEFAULT_SAMPLE_RATE_HZ as usize * DEFAULT_CHANNELS as usize * 30) / 1000;
/// 2 ms linear crossfade window (`96` stereo frames = `192` samples) for inaudible clock-drift trims.
const DRIFT_CROSSFADE_SAMPLES: usize =
    (DEFAULT_SAMPLE_RATE_HZ as usize * DEFAULT_CHANNELS as usize * 2) / 1000;

/// Lock-free diagnostic counters for `WasapiAudioPlayback`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PlaybackDebugStats {
    pub ring_fill_ms: u32,
    pub underrun_samples: u64,
    pub rebuffer_count: u64,
    pub overflow_count: u64,
}

/// Active WASAPI playback handle implementing `relay_core::audio::AudioPlaybackSink`.
pub struct WasapiAudioPlayback {
    producer: Mutex<Producer<f32>>,
    gain_bits: Arc<AtomicU32>,
    muted: Arc<AtomicBool>,
    prebuffer_samples: Arc<AtomicUsize>,
    ring_fill_ms: Arc<AtomicU32>,
    underrun_samples: Arc<AtomicU64>,
    rebuffer_count: Arc<AtomicU64>,
    overflow_count: Arc<AtomicU64>,
    stop_flag: Arc<AtomicBool>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl WasapiAudioPlayback {
    /// Opens the default Windows playback device in shared event-driven mode at 48 kHz stereo `f32`.
    pub fn start() -> Result<Self, WindowsAudioError> {
        Self::start_on_device(None)
    }

    /// Opens either a specific Windows render endpoint by device ID (e.g. VB-Audio Virtual Cable)
    /// or the system default playback device when `device_id` is `None`.
    pub fn start_on_device(device_id: Option<&str>) -> Result<Self, WindowsAudioError> {
        let (producer, consumer) = RingBuffer::<f32>::new(PLAYBACK_RING_SAMPLES);
        let gain_bits = Arc::new(AtomicU32::new(1.0f32.to_bits()));
        let muted = Arc::new(AtomicBool::new(false));
        let prebuffer_samples = Arc::new(AtomicUsize::new(PREBUFFER_SAMPLES));
        let ring_fill_ms = Arc::new(AtomicU32::new(0));
        let underrun_samples = Arc::new(AtomicU64::new(0));
        let rebuffer_count = Arc::new(AtomicU64::new(0));
        let overflow_count = Arc::new(AtomicU64::new(0));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let (init_tx, init_rx) = mpsc::sync_channel::<Result<(), String>>(1);

        let target_device_id = device_id.map(str::to_string);
        let gain_for_worker = Arc::clone(&gain_bits);
        let muted_for_worker = Arc::clone(&muted);
        let prebuffer_for_worker = Arc::clone(&prebuffer_samples);
        let fill_for_worker = Arc::clone(&ring_fill_ms);
        let underrun_for_worker = Arc::clone(&underrun_samples);
        let rebuf_for_worker = Arc::clone(&rebuffer_count);
        let stop_for_worker = Arc::clone(&stop_flag);

        let worker = thread::Builder::new()
            .name("airrelay-wasapi-playback".into())
            .spawn(move || {
                run_playback_loop(
                    target_device_id,
                    consumer,
                    gain_for_worker,
                    muted_for_worker,
                    prebuffer_for_worker,
                    fill_for_worker,
                    underrun_for_worker,
                    rebuf_for_worker,
                    stop_for_worker,
                    init_tx,
                );
            })
            .map_err(|err| WindowsAudioError::Wasapi(err.to_string()))?;

        match init_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                producer: Mutex::new(producer),
                gain_bits,
                muted,
                prebuffer_samples,
                ring_fill_ms,
                underrun_samples,
                rebuffer_count,
                overflow_count,
                stop_flag,
                worker: Mutex::new(Some(worker)),
            }),
            Ok(Err(err)) => {
                stop_flag.store(true, Ordering::Release);
                let _ = worker.join();
                Err(WindowsAudioError::Wasapi(err))
            }
            Err(_) => Err(WindowsAudioError::Wasapi("WASAPI 播放线程异常退出".into())),
        }
    }

    pub fn debug_stats(&self) -> PlaybackDebugStats {
        PlaybackDebugStats {
            ring_fill_ms: self.ring_fill_ms.load(Ordering::Relaxed),
            underrun_samples: self.underrun_samples.load(Ordering::Relaxed),
            rebuffer_count: self.rebuffer_count.load(Ordering::Relaxed),
            overflow_count: self.overflow_count.load(Ordering::Relaxed),
        }
    }

    /// Updates the playback pre-buffer hysteresis (`5..=80 ms`) atomically without restarting WASAPI.
    pub fn set_prebuffer_ms(&self, ms: u16) {
        let clamped_ms = usize::from(ms.clamp(5, 80));
        let samples =
            (DEFAULT_SAMPLE_RATE_HZ as usize * DEFAULT_CHANNELS as usize * clamped_ms) / 1000;
        self.prebuffer_samples
            .store(samples.min(PLAYBACK_RING_SAMPLES / 2), Ordering::Relaxed);
    }

    pub fn stop(&self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Ok(mut guard) = self.worker.lock()
            && let Some(handle) = guard.take()
        {
            let _ = handle.join();
        }
    }
}

impl AudioPlaybackSink for WasapiAudioPlayback {
    fn push_interleaved_stereo(&self, samples: &[f32]) -> bool {
        let Ok(mut prod) = self.producer.lock() else {
            return false;
        };
        // Never write a partial frame or split an L/R stereo pair on overflow.
        if prod.slots() < samples.len() {
            self.overflow_count.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        for &sample in samples {
            if prod.push(sample).is_err() {
                self.overflow_count.fetch_add(1, Ordering::Relaxed);
                return false;
            }
        }
        true
    }

    fn set_gain(&self, gain: f32) {
        self.gain_bits
            .store(gain.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
    }

    fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Ordering::Relaxed);
    }
}

impl Drop for WasapiAudioPlayback {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Enumerates active Windows audio output endpoints, prioritizing detected virtual audio devices
/// (e.g. VB-Audio Virtual Cable, VoiceMeeter) for M2/M3 virtual microphone routing validation.
pub fn list_audio_output_devices() -> Vec<AudioOutputDeviceEntry> {
    let _ = initialize_mta();
    let default_id = get_default_device(&Direction::Render)
        .ok()
        .and_then(|dev| dev.get_id().ok());
    let Ok(collection) = DeviceCollection::new(&Direction::Render) else {
        return Vec::new();
    };

    let mut devices = Vec::new();
    for item in &collection {
        let Ok(device) = item else {
            continue;
        };
        let Ok(id) = device.get_id() else {
            continue;
        };
        let Ok(name) = device.get_friendlyname() else {
            continue;
        };
        let is_default = default_id.as_deref() == Some(id.as_str());
        let is_virtual = is_known_virtual_audio_device(&name);
        devices.push(AudioOutputDeviceEntry {
            id,
            name,
            is_default,
            is_virtual,
        });
    }

    devices.sort_by(|a, b| {
        b.is_virtual
            .cmp(&a.is_virtual)
            .then_with(|| b.is_default.cmp(&a.is_default))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    devices
}

fn is_known_virtual_audio_device(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [
        "cable input",
        "vb-audio",
        "voicemeeter",
        "virtual",
        "airrelay",
        "wave link",
        "sonar",
        "blackhole",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
}

fn resolve_render_device(device_id: Option<&str>) -> Result<wasapi::Device, String> {
    let Some(target_id) = device_id else {
        return get_default_device(&Direction::Render).map_err(|e| e.to_string());
    };
    let collection = DeviceCollection::new(&Direction::Render).map_err(|e| e.to_string())?;
    for item in &collection {
        let Ok(device) = item else {
            continue;
        };
        if device.get_id().ok().as_deref() == Some(target_id) {
            return Ok(device);
        }
    }
    Err("未找到所选音频输出设备（可能已断开）".into())
}

#[allow(clippy::too_many_arguments)]
fn run_playback_loop(
    target_device_id: Option<String>,
    mut consumer: Consumer<f32>,
    gain_bits: Arc<AtomicU32>,
    muted: Arc<AtomicBool>,
    prebuffer_samples: Arc<AtomicUsize>,
    ring_fill_ms: Arc<AtomicU32>,
    underrun_samples: Arc<AtomicU64>,
    rebuffer_count: Arc<AtomicU64>,
    stop_flag: Arc<AtomicBool>,
    init_tx: mpsc::SyncSender<Result<(), String>>,
) {
    let setup = (|| -> Result<(wasapi::AudioClient, wasapi::AudioRenderClient, wasapi::Handle, usize), String> {
        let _ = initialize_mta();
        let device = resolve_render_device(target_device_id.as_deref())?;
        let mut audio_client = device.get_iaudioclient().map_err(|e| e.to_string())?;

        let desired_format = WaveFormat::new(
            32,
            32,
            &SampleType::Float,
            DEFAULT_SAMPLE_RATE_HZ as usize,
            DEFAULT_CHANNELS as usize,
            None,
        );
        let (def_time, _min_time) = audio_client
            .get_device_period()
            .map_err(|e| e.to_string())?;
        let mode = StreamMode::EventsShared {
            autoconvert: true,
            buffer_duration_hns: def_time,
        };
        audio_client
            .initialize_client(&desired_format, &Direction::Render, &mode)
            .map_err(|e| e.to_string())?;
        let h_event = audio_client.set_get_eventhandle().map_err(|e| e.to_string())?;
        let buffer_frames = audio_client.get_buffer_size().map_err(|e| e.to_string())? as usize;
        let render_client = audio_client
            .get_audiorenderclient()
            .map_err(|e| e.to_string())?;
        audio_client.start_stream().map_err(|e| e.to_string())?;
        Ok((audio_client, render_client, h_event, buffer_frames))
    })();

    let (audio_client, render_client, h_event, buffer_frames) = match setup {
        Ok(parts) => {
            let _ = init_tx.send(Ok(()));
            parts
        }
        Err(err) => {
            let _ = init_tx.send(Err(err));
            return;
        }
    };

    let channels = DEFAULT_CHANNELS as usize;
    let block_align = channels * 4;
    let mut byte_buf = vec![0u8; buffer_frames * block_align];
    let mut buffering = true;
    let mut last_output = [0.0f32; 2];
    let mut consecutive_empty: usize = 0;
    let mut crossfade_tail = Vec::<f32>::with_capacity(DRIFT_CROSSFADE_SAMPLES);
    let mut crossfade_pos: usize = 0;

    let samples_per_ms = (DEFAULT_SAMPLE_RATE_HZ as usize * channels) / 1000;

    while !stop_flag.load(Ordering::Acquire) {
        // Gently trim whole stereo frames if USB DAC clock drift pushes fill above high-water mark,
        // capturing a 2 ms tail to crossfade into the post-trim stream without an audible click.
        let current_slots = consumer.slots();
        if current_slots > HIGH_WATER_TRIM_SAMPLES {
            crossfade_tail.clear();
            for _ in 0..DRIFT_CROSSFADE_SAMPLES {
                match consumer.pop() {
                    Ok(s) => crossfade_tail.push(s),
                    Err(_) => break,
                }
            }
            crossfade_pos = 0;
            let remaining = consumer.slots();
            if remaining > DRIFT_TARGET_SAMPLES {
                let excess = (remaining - DRIFT_TARGET_SAMPLES) & !1;
                for _ in 0..excess {
                    let _ = consumer.pop();
                }
            }
        }
        let fill_ms = (consumer.slots() / samples_per_ms.max(1)) as u32;
        ring_fill_ms.store(fill_ms, Ordering::Relaxed);
        let Ok(padding) = audio_client.get_current_padding() else {
            let _ = h_event.wait_for_event(25);
            continue;
        };
        let avail_frames = buffer_frames.saturating_sub(padding as usize);
        if avail_frames == 0 {
            let _ = h_event.wait_for_event(25);
            continue;
        }

        let is_muted = muted.load(Ordering::Relaxed);
        let gain = if is_muted {
            0.0
        } else {
            f32::from_bits(gain_bits.load(Ordering::Relaxed))
        };

        if buffering {
            let target_prebuffer = prebuffer_samples.load(Ordering::Relaxed);
            if consumer.slots() >= target_prebuffer {
                buffering = false;
                consecutive_empty = 0;
            } else {
                let total_bytes = avail_frames * block_align;
                if byte_buf.len() < total_bytes {
                    byte_buf.resize(total_bytes, 0);
                }
                byte_buf[..total_bytes].fill(0);
                last_output = [0.0, 0.0];
                let _ = render_client.write_to_device(avail_frames, &byte_buf[..total_bytes], None);
                let _ = h_event.wait_for_event(25);
                continue;
            }
        }

        let ready_frames = consumer.slots() / channels;
        // Write only as many frames as are ready while WASAPI still has buffered `padding`
        // frames playing; only pad with fade-out silence when the device buffer is dry.
        let frames_to_write = if ready_frames >= avail_frames {
            avail_frames
        } else if padding > 0 && ready_frames > 0 {
            ready_frames
        } else if padding > 0 {
            let _ = h_event.wait_for_event(10);
            continue;
        } else {
            avail_frames
        };

        let total_samples = frames_to_write * channels;
        let total_bytes = frames_to_write * block_align;
        if byte_buf.len() < total_bytes {
            byte_buf.resize(total_bytes, 0);
        }

        for idx in 0..total_samples {
            let ch = idx % 2;
            let sample = match consumer.pop() {
                Ok(mut raw_sample) => {
                    consecutive_empty = 0;
                    if crossfade_pos < crossfade_tail.len() {
                        let denom = (crossfade_tail.len() / channels).max(1) as f32;
                        let t = ((crossfade_pos / channels) as f32 / denom).clamp(0.0, 1.0);
                        raw_sample = crossfade_tail[crossfade_pos] * (1.0 - t) + raw_sample * t;
                        crossfade_pos += 1;
                        if crossfade_pos >= crossfade_tail.len() {
                            crossfade_tail.clear();
                            crossfade_pos = 0;
                        }
                    }
                    let s = (raw_sample * gain).clamp(-0.98, 0.98);
                    last_output[ch] = s;
                    s
                }
                Err(_) => {
                    consecutive_empty += 1;
                    underrun_samples.fetch_add(1, Ordering::Relaxed);
                    // Smooth exponential fade-out on underrun prevents sharp DC step pops/clicks.
                    last_output[ch] *= 0.92;
                    if last_output[ch].abs() < 1e-5 {
                        last_output[ch] = 0.0;
                    }
                    last_output[ch]
                }
            };
            let bytes = sample.to_le_bytes();
            let offset = idx * 4;
            byte_buf[offset..offset + 4].copy_from_slice(&bytes);
        }
        if consecutive_empty >= UNDERRUN_REBUFFER_SAMPLES {
            buffering = true;
            consecutive_empty = 0;
            rebuffer_count.fetch_add(1, Ordering::Relaxed);
        }

        let _ = render_client.write_to_device(frames_to_write, &byte_buf[..total_bytes], None);
        let _ = h_event.wait_for_event(25);
    }

    let _ = audio_client.stop_stream();
}

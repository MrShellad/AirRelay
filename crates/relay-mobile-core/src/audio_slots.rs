//! Real-time non-blocking TX/RX audio ring slots and background framing/denoise worker.
//!
//! Decoupled from discovery, pairing, and remote control so OS audio callbacks never contend
//! with network or UI snapshot polling.

#![forbid(unsafe_code)]

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering},
        mpsc::{SyncSender, TrySendError},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use relay_core::{
    audio::{AudioPlaybackSink, compute_stereo_levels},
    denoise::{DenoiseMode, VoiceDenoiser},
};
use relay_protocol::media::{DEFAULT_CHANNELS, PCM_SAMPLES_PER_CHANNEL};
use rtrb::{Consumer, Producer, RingBuffer};

/// Interleaved stereo `f32` samples per 5 ms frame at 48 kHz (`240 * 2 = 480`).
pub const FRAME_SAMPLES_INTERLEAVED: usize = PCM_SAMPLES_PER_CHANNEL * DEFAULT_CHANNELS as usize;

/// Bounded outbound audio frame queue (`64 * 5 ms = 320 ms` ceiling) so even 100 ms OS capture
/// bursts never drop frames, while real-time 5 ms RemoteIO callbacks stay near-zero depth.
pub const AUDIO_TX_QUEUE_CAPACITY: usize = 64;

/// Maximum samples queued between the real-time callback and the framing worker (160 ms).
const MAX_PENDING_SAMPLES: usize = FRAME_SAMPLES_INTERLEAVED * 32;

/// Result of pushing microphone samples into the non-blocking ingest slot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioPushOutcome {
    Accepted,
    DroppedBackpressure,
}

/// The callback only copies samples into a preallocated SPSC ring. Framing, denoising,
/// level measurement, and outbound queueing run on the dedicated worker.
pub struct AudioIngestSlot {
    producer: Mutex<Producer<f32>>,
    sender: Arc<Mutex<Option<SyncSender<Vec<f32>>>>>,
    active: AtomicBool,
    generation: Arc<AtomicU64>,
    generation_ack: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    pushed_frames: Arc<AtomicU64>,
    dropped_frames: Arc<AtomicU64>,
    level_l_bits: Arc<AtomicU32>,
    level_r_bits: Arc<AtomicU32>,
    denoise_level: Arc<AtomicU8>,
}

impl AudioIngestSlot {
    pub fn new() -> Self {
        let (producer, consumer) = RingBuffer::<f32>::new(MAX_PENDING_SAMPLES);
        let sender = Arc::new(Mutex::new(None));
        let generation = Arc::new(AtomicU64::new(0));
        let generation_ack = Arc::new(AtomicU64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let pushed_frames = Arc::new(AtomicU64::new(0));
        let dropped_frames = Arc::new(AtomicU64::new(0));
        let level_l_bits = Arc::new(AtomicU32::new(0.0f32.to_bits()));
        let level_r_bits = Arc::new(AtomicU32::new(0.0f32.to_bits()));
        let denoise_level = Arc::new(AtomicU8::new(DenoiseMode::Off.as_u8()));
        let worker = {
            let sender = Arc::clone(&sender);
            let generation = Arc::clone(&generation);
            let generation_ack = Arc::clone(&generation_ack);
            let stop = Arc::clone(&stop);
            let pushed = Arc::clone(&pushed_frames);
            let dropped = Arc::clone(&dropped_frames);
            let left = Arc::clone(&level_l_bits);
            let right = Arc::clone(&level_r_bits);
            let denoise = Arc::clone(&denoise_level);
            thread::Builder::new()
                .name("airrelay-ios-audio-ingest".into())
                .spawn(move || {
                    run_audio_ingest_worker(
                        consumer,
                        sender,
                        generation,
                        generation_ack,
                        stop,
                        pushed,
                        dropped,
                        left,
                        right,
                        denoise,
                    )
                })
                .expect("audio ingest worker must start")
        };
        Self {
            producer: Mutex::new(producer),
            sender,
            active: AtomicBool::new(false),
            generation,
            generation_ack,
            stop,
            worker: Some(worker),
            pushed_frames,
            dropped_frames,
            level_l_bits,
            level_r_bits,
            denoise_level,
        }
    }

    pub fn set_denoise_level(&self, level: u8) {
        self.denoise_level
            .store(DenoiseMode::from_u8(level).as_u8(), Ordering::Relaxed);
    }

    pub fn denoise_level(&self) -> u8 {
        self.denoise_level.load(Ordering::Relaxed)
    }

    pub fn install_sender(&self, tx: SyncSender<Vec<f32>>) {
        self.active.store(false, Ordering::Release);
        if let Ok(mut sender) = self.sender.lock() {
            *sender = Some(tx);
        }
        let next_generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        if let Some(worker) = &self.worker {
            worker.thread().unpark();
        }
        while self.generation_ack.load(Ordering::Acquire) < next_generation {
            thread::sleep(Duration::from_millis(1));
        }
        self.dropped_frames.store(0, Ordering::Relaxed);
        self.pushed_frames.store(0, Ordering::Relaxed);
        self.active.store(true, Ordering::Release);
    }

    pub fn clear_sender(&self) {
        self.active.store(false, Ordering::Release);
        if let Ok(mut sender) = self.sender.lock() {
            *sender = None;
        }
        self.generation.fetch_add(1, Ordering::AcqRel);
        if let Some(worker) = &self.worker {
            worker.thread().unpark();
        }
        self.level_l_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
        self.level_r_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
    }

    /// Hot-path ingest for interleaved 48 kHz stereo `f32` samples.
    /// Uses `try_lock` on the producer only; it never allocates, denoises, or waits for the network.
    pub fn push_interleaved_f32(&self, samples: &[f32]) -> AudioPushOutcome {
        if samples.is_empty() {
            return AudioPushOutcome::Accepted;
        }
        if !self.active.load(Ordering::Acquire) {
            return AudioPushOutcome::Accepted;
        }
        let Ok(mut producer) = self.producer.try_lock() else {
            self.dropped_frames.fetch_add(1, Ordering::Relaxed);
            return AudioPushOutcome::DroppedBackpressure;
        };
        if producer.slots() < samples.len() {
            self.dropped_frames.fetch_add(1, Ordering::Relaxed);
            return AudioPushOutcome::DroppedBackpressure;
        }
        for &sample in samples {
            let _ = producer.push(sample);
        }
        AudioPushOutcome::Accepted
    }

    pub fn levels(&self) -> (f32, f32) {
        (
            f32::from_bits(self.level_l_bits.load(Ordering::Relaxed)),
            f32::from_bits(self.level_r_bits.load(Ordering::Relaxed)),
        )
    }

    pub fn pushed_frames(&self) -> u64 {
        self.pushed_frames.load(Ordering::Relaxed)
    }

    pub fn dropped_frames(&self) -> u64 {
        self.dropped_frames.load(Ordering::Relaxed)
    }

    pub fn reset_diagnostics(&self) {
        self.pushed_frames.store(0, Ordering::Relaxed);
        self.dropped_frames.store(0, Ordering::Relaxed);
    }
}

impl Drop for AudioIngestSlot {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_audio_ingest_worker(
    mut consumer: Consumer<f32>,
    sender: Arc<Mutex<Option<SyncSender<Vec<f32>>>>>,
    generation: Arc<AtomicU64>,
    generation_ack: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    pushed: Arc<AtomicU64>,
    dropped: Arc<AtomicU64>,
    left: Arc<AtomicU32>,
    right: Arc<AtomicU32>,
    denoise_level: Arc<AtomicU8>,
) {
    let mut seen_generation = 0;
    let mut denoiser = VoiceDenoiser::new(
        relay_protocol::media::DEFAULT_SAMPLE_RATE_HZ,
        DEFAULT_CHANNELS,
    );
    while !stop.load(Ordering::Acquire) {
        let current_generation = generation.load(Ordering::Acquire);
        if current_generation != seen_generation {
            while consumer.pop().is_ok() {}
            seen_generation = current_generation;
            generation_ack.store(current_generation, Ordering::Release);
        }
        let tx = sender.lock().ok().and_then(|guard| guard.clone());
        let Some(tx) = tx else {
            thread::park();
            continue;
        };
        if consumer.slots() < FRAME_SAMPLES_INTERLEAVED {
            // Leave the real-time producer free of OS wakeups while audio is flowing.
            thread::park_timeout(Duration::from_millis(2));
            continue;
        }
        let mut frame = Vec::with_capacity(FRAME_SAMPLES_INTERLEAVED);
        for _ in 0..FRAME_SAMPLES_INTERLEAVED {
            if let Ok(sample) = consumer.pop() {
                frame.push(sample);
            }
        }
        if frame.len() != FRAME_SAMPLES_INTERLEAVED {
            continue;
        }
        let (lvl_l, lvl_r) = compute_stereo_levels(&frame, DEFAULT_CHANNELS);
        left.store(lvl_l.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        right.store(lvl_r.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        denoiser.set_mode(DenoiseMode::from_u8(denoise_level.load(Ordering::Relaxed)));
        denoiser.process_interleaved(&mut frame);
        match tx.try_send(frame) {
            Ok(()) => {
                pushed.fetch_add(1, Ordering::Relaxed);
            }
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => {
                dropped.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

impl Default for AudioIngestSlot {
    fn default() -> Self {
        Self::new()
    }
}

/// Lock-free SPSC ring buffer capacity: ~250 ms of 48 kHz stereo `f32` samples (aligned with PC WASAPI).
const MAX_RX_PLAYBACK_SAMPLES: usize = FRAME_SAMPLES_INTERLEAVED * 50;

/// Pre-buffer threshold (`4 * 5 ms = 20 ms`) before starting playback after underrun to absorb Wi-Fi jitter.
const RX_PLAYBACK_PREBUFFER_SAMPLES: usize = FRAME_SAMPLES_INTERLEAVED * 4;

/// Sustained empty-sample threshold (`5 ms`) before re-engaging pre-buffer hysteresis (aligned with PC).
const RX_UNDERRUN_REBUFFER_SAMPLES: usize = FRAME_SAMPLES_INTERLEAVED;

/// High-water ceiling (`80 ms`) to absorb PC-to-mobile crystal clock drift & Wi-Fi bursts without hard overflow.
const RX_HIGH_WATER_TRIM_SAMPLES: usize = FRAME_SAMPLES_INTERLEAVED * 16;

/// Target steady-state level (`30 ms`) after a high-water clock-drift trim (aligned with PC).
const RX_DRIFT_TARGET_SAMPLES: usize = FRAME_SAMPLES_INTERLEAVED * 6;

/// 2 ms linear crossfade window (`96` stereo frames = `192` samples) for inaudible clock-drift trims.
const RX_DRIFT_CROSSFADE_SAMPLES: usize = 96 * DEFAULT_CHANNELS as usize;

/// Lock-free SPSC incoming PC audio playback buffer implementing `AudioPlaybackSink`.
///
/// Decoupling rule (aligned with `relay-windows::playback::WasapiAudioPlayback`):
/// - Producer side (`producer`) is written exclusively by `QuinnAudioTransport` receive tasks.
/// - Consumer side (`consumer`) is read exclusively by iOS/Android real-time audio render callbacks.
/// - Because `rtrb` is wait-free SPSC, high-rate Hi-Res 24-bit packets (400 pkt/s) NEVER contend
///   with CoreAudio/AAudio render callbacks.
pub struct AudioReceiveSlot {
    producer: Mutex<Producer<f32>>,
    consumer: Mutex<AudioReceiveConsumer>,
    enabled: AtomicBool,
    muted: AtomicBool,
    gain_bits: AtomicU32,
    clear_generation: AtomicU64,
    ring_fill_ms: AtomicU32,
    overflow_drops: AtomicU64,
    drift_trims: AtomicU64,
    level_l_bits: AtomicU32,
    level_r_bits: AtomicU32,
}

struct AudioReceiveConsumer {
    consumer: Consumer<f32>,
    observed_clear_gen: u64,
    buffering: bool,
    consecutive_empty: usize,
    last_output: [f32; 2],
    crossfade_tail: Vec<f32>,
    crossfade_pos: usize,
}

impl AudioReceiveSlot {
    pub fn new() -> Self {
        let (producer, consumer) = RingBuffer::new(MAX_RX_PLAYBACK_SAMPLES);
        Self {
            producer: Mutex::new(producer),
            consumer: Mutex::new(AudioReceiveConsumer {
                consumer,
                observed_clear_gen: 0,
                buffering: true,
                consecutive_empty: 0,
                last_output: [0.0; 2],
                crossfade_tail: Vec::with_capacity(RX_DRIFT_CROSSFADE_SAMPLES),
                crossfade_pos: 0,
            }),
            enabled: AtomicBool::new(false),
            muted: AtomicBool::new(false),
            gain_bits: AtomicU32::new(1.0f32.to_bits()),
            clear_generation: AtomicU64::new(0),
            ring_fill_ms: AtomicU32::new(0),
            overflow_drops: AtomicU64::new(0),
            drift_trims: AtomicU64::new(0),
            level_l_bits: AtomicU32::new(0.0f32.to_bits()),
            level_r_bits: AtomicU32::new(0.0f32.to_bits()),
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Release);
        if !enabled {
            self.clear();
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
    }

    pub fn is_muted(&self) -> bool {
        self.muted.load(Ordering::Acquire)
    }

    pub fn gain(&self) -> f32 {
        f32::from_bits(self.gain_bits.load(Ordering::Relaxed))
    }

    pub fn clear(&self) {
        self.clear_generation.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut guard) = self.consumer.try_lock() {
            Self::drain_consumer_locked(&mut guard, self.clear_generation.load(Ordering::Acquire));
        }
        self.ring_fill_ms.store(0, Ordering::Relaxed);
        self.level_l_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
        self.level_r_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
    }

    pub fn reset_diagnostics(&self) {
        self.overflow_drops.store(0, Ordering::Relaxed);
        self.drift_trims.store(0, Ordering::Relaxed);
    }

    fn drain_consumer_locked(state: &mut AudioReceiveConsumer, target_gen: u64) {
        let slots = state.consumer.slots();
        if slots > 0 {
            let _ = state
                .consumer
                .read_chunk(slots)
                .map(|chunk| chunk.commit_all());
        }
        state.observed_clear_gen = target_gen;
        state.buffering = true;
        state.consecutive_empty = 0;
        state.last_output = [0.0; 2];
        state.crossfade_tail.clear();
        state.crossfade_pos = 0;
    }

    /// Hot-path non-blocking pull invoked from CoreAudio/AAudio's output render thread.
    /// Writes up to `dst.len()` interleaved 48 kHz stereo `f32` samples with PC-aligned
    /// 80 ms high-water clock-drift crossfade trim and 5 ms underrun hysteresis.
    pub fn pull_interleaved_f32(&self, dst: &mut [f32]) -> usize {
        dst.fill(0.0);
        if dst.is_empty() || !self.enabled.load(Ordering::Acquire) {
            return 0;
        }
        let Ok(mut state) = self.consumer.try_lock() else {
            return 0;
        };

        let target_gen = self.clear_generation.load(Ordering::Acquire);
        if state.observed_clear_gen != target_gen {
            Self::drain_consumer_locked(&mut state, target_gen);
            self.ring_fill_ms.store(0, Ordering::Relaxed);
            return 0;
        }

        // Gently trim whole stereo frames if crystal clock drift or Wi-Fi bursts push fill
        // above 80 ms high-water mark, crossfading a 2 ms tail into the post-trim stream.
        let current_slots = state.consumer.slots();
        if current_slots > RX_HIGH_WATER_TRIM_SAMPLES {
            state.crossfade_tail.clear();
            for _ in 0..RX_DRIFT_CROSSFADE_SAMPLES {
                match state.consumer.pop() {
                    Ok(sample) => state.crossfade_tail.push(sample),
                    Err(_) => break,
                }
            }
            state.crossfade_pos = 0;
            let remaining = state.consumer.slots();
            if remaining > RX_DRIFT_TARGET_SAMPLES {
                let excess = (remaining - RX_DRIFT_TARGET_SAMPLES) & !1;
                if excess > 0 {
                    let _ = state
                        .consumer
                        .read_chunk(excess)
                        .map(|chunk| chunk.commit_all());
                }
            }
            self.drift_trims.fetch_add(1, Ordering::Relaxed);
        }

        let slots_before = state.consumer.slots();
        if state.buffering {
            if slots_before < RX_PLAYBACK_PREBUFFER_SAMPLES {
                let fill_ms = (slots_before / (usize::from(DEFAULT_CHANNELS) * 48)) as u32;
                self.ring_fill_ms.store(fill_ms, Ordering::Relaxed);
                return 0;
            }
            state.buffering = false;
            state.consecutive_empty = 0;
        }

        let muted = self.muted.load(Ordering::Relaxed);
        let gain = if muted {
            0.0
        } else {
            f32::from_bits(self.gain_bits.load(Ordering::Relaxed))
        };

        let sample_pairs = dst.len() / 2;
        let mut live_samples = 0usize;
        for frame_idx in 0..sample_pairs {
            let base = frame_idx * 2;
            match (state.consumer.pop(), state.consumer.pop()) {
                (Ok(mut l), Ok(mut r)) => {
                    if state.crossfade_pos + 1 < state.crossfade_tail.len() {
                        let t = (state.crossfade_pos as f32) / (state.crossfade_tail.len() as f32);
                        let old_l = state.crossfade_tail[state.crossfade_pos];
                        let old_r = state.crossfade_tail[state.crossfade_pos + 1];
                        l = old_l * (1.0 - t) + l * t;
                        r = old_r * (1.0 - t) + r * t;
                        state.crossfade_pos += 2;
                        if state.crossfade_pos >= state.crossfade_tail.len() {
                            state.crossfade_tail.clear();
                            state.crossfade_pos = 0;
                        }
                    }
                    let out_l = (l * gain).clamp(-1.0, 1.0);
                    let out_r = (r * gain).clamp(-1.0, 1.0);
                    dst[base] = out_l;
                    dst[base + 1] = out_r;
                    state.last_output = [out_l, out_r];
                    state.consecutive_empty = 0;
                    live_samples += 2;
                }
                _ => {
                    // Gently decay last sample during transient empty gaps; only re-engage
                    // 20 ms prebuffer after 5 ms of sustained emptiness (matches PC WASAPI).
                    state.last_output[0] *= 0.92;
                    state.last_output[1] *= 0.92;
                    dst[base] = state.last_output[0];
                    dst[base + 1] = state.last_output[1];
                    state.consecutive_empty += 2;
                    if state.consecutive_empty >= RX_UNDERRUN_REBUFFER_SAMPLES {
                        state.buffering = true;
                        state.last_output = [0.0; 2];
                    }
                }
            }
        }

        let remaining_ms = (state.consumer.slots() / (usize::from(DEFAULT_CHANNELS) * 48)) as u32;
        self.ring_fill_ms.store(remaining_ms, Ordering::Relaxed);
        live_samples
    }

    pub fn levels(&self) -> (f32, f32) {
        (
            f32::from_bits(self.level_l_bits.load(Ordering::Relaxed)),
            f32::from_bits(self.level_r_bits.load(Ordering::Relaxed)),
        )
    }

    pub fn overflow_drops(&self) -> u64 {
        self.overflow_drops.load(Ordering::Relaxed)
    }

    pub fn drift_trims(&self) -> u64 {
        self.drift_trims.load(Ordering::Relaxed)
    }

    pub fn buffered_ms(&self) -> u32 {
        self.ring_fill_ms.load(Ordering::Relaxed)
    }
}

impl Default for AudioReceiveSlot {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioPlaybackSink for AudioReceiveSlot {
    fn push_interleaved_stereo(&self, samples: &[f32]) -> bool {
        if samples.is_empty() {
            return true;
        }
        let (lvl_l, lvl_r) = compute_stereo_levels(samples, DEFAULT_CHANNELS);
        self.level_l_bits
            .store(lvl_l.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        self.level_r_bits
            .store(lvl_r.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);

        if !self.enabled.load(Ordering::Acquire) {
            return true;
        }

        let Ok(mut producer) = self.producer.lock() else {
            self.overflow_drops.fetch_add(1, Ordering::Relaxed);
            return false;
        };

        let free = producer.slots();
        let to_write = samples.len().min(free) & !1;
        if to_write > 0
            && let Ok(mut chunk) = producer.write_chunk(to_write)
        {
            let (first, second) = chunk.as_mut_slices();
            let split = first.len();
            first.copy_from_slice(&samples[..split]);
            if !second.is_empty() {
                second.copy_from_slice(&samples[split..to_write]);
            }
            chunk.commit_all();
        }

        let filled_samples = MAX_RX_PLAYBACK_SAMPLES.saturating_sub(producer.slots());
        let fill_ms = (filled_samples / (usize::from(DEFAULT_CHANNELS) * 48)) as u32;
        self.ring_fill_ms.store(fill_ms, Ordering::Relaxed);

        if to_write < (samples.len() & !1) {
            self.overflow_drops.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        true
    }

    fn set_gain(&self, gain: f32) {
        self.gain_bits
            .store(gain.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
    }

    fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Ordering::Release);
    }
}

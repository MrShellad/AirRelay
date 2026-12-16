//! Real-time non-blocking TX/RX audio ring slots and background framing/denoise worker.
//!
//! Decoupled from discovery, pairing, and remote control so OS audio callbacks never contend
//! with network or UI snapshot polling.

#![forbid(unsafe_code)]

use std::{
    collections::VecDeque,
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
}

impl Drop for AudioIngestSlot {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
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
        if tx.is_none() {
            thread::sleep(Duration::from_millis(10));
            continue;
        }
        if consumer.slots() < FRAME_SAMPLES_INTERLEAVED {
            thread::sleep(Duration::from_millis(1));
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
        if let Some(tx) = tx {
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
}

impl Default for AudioIngestSlot {
    fn default() -> Self {
        Self::new()
    }
}

/// Maximum buffered incoming PC playback samples (`12 * 5 ms = 60 ms` stereo ceiling).
/// When exceeded (e.g. during initial CoreAudio startup), trims oldest samples back down
/// to `RX_PLAYBACK_PREBUFFER_SAMPLES` so playback stays low-latency without trapping backlog.
const MAX_RX_PLAYBACK_SAMPLES: usize = FRAME_SAMPLES_INTERLEAVED * 12;

/// Pre-buffer threshold (`4 * 5 ms = 20 ms`) before starting playback after underrun to absorb Wi-Fi jitter.
const RX_PLAYBACK_PREBUFFER_SAMPLES: usize = FRAME_SAMPLES_INTERLEAVED * 4;

/// Lock-avoiding incoming PC audio playback buffer implementing `AudioPlaybackSink`.
///
/// Decoupling rule:
/// - Written by `QuinnAudioTransport` receive tasks (QUIC or plain LAN UDP).
/// - Read by iOS CoreAudio playback render callback via `pull_interleaved_f32` (`try_lock`, never blocks).
pub struct AudioReceiveSlot {
    ring: Mutex<AudioReceiveRing>,
    enabled: AtomicBool,
    muted: AtomicBool,
    gain_bits: AtomicU32,
    overflow_drops: AtomicU64,
    level_l_bits: AtomicU32,
    level_r_bits: AtomicU32,
}

struct AudioReceiveRing {
    samples: VecDeque<f32>,
    buffering: bool,
}

impl AudioReceiveSlot {
    pub fn new() -> Self {
        Self {
            ring: Mutex::new(AudioReceiveRing {
                samples: VecDeque::with_capacity(MAX_RX_PLAYBACK_SAMPLES),
                buffering: true,
            }),
            enabled: AtomicBool::new(false),
            muted: AtomicBool::new(false),
            gain_bits: AtomicU32::new(1.0f32.to_bits()),
            overflow_drops: AtomicU64::new(0),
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
        if let Ok(mut guard) = self.ring.lock() {
            guard.samples.clear();
            guard.buffering = true;
        }
        self.level_l_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
        self.level_r_bits.store(0.0f32.to_bits(), Ordering::Relaxed);
    }

    /// Hot-path non-blocking pull invoked from CoreAudio's output render thread.
    /// Writes up to `dst.len()` interleaved 48 kHz stereo `f32` samples and zero-fills any remainder.
    pub fn pull_interleaved_f32(&self, dst: &mut [f32]) -> usize {
        dst.fill(0.0);
        if dst.is_empty() || !self.enabled.load(Ordering::Acquire) {
            return 0;
        }
        let Ok(mut guard) = self.ring.try_lock() else {
            return 0;
        };
        if guard.buffering {
            if guard.samples.len() < RX_PLAYBACK_PREBUFFER_SAMPLES {
                return 0;
            }
            guard.buffering = false;
        }
        let avail = guard.samples.len().min(dst.len()) & !1;
        if avail == 0 {
            guard.buffering = true;
            return 0;
        }
        let muted = self.muted.load(Ordering::Relaxed);
        let gain = if muted {
            0.0
        } else {
            f32::from_bits(self.gain_bits.load(Ordering::Relaxed))
        };
        for slot in dst.iter_mut().take(avail) {
            if let Some(sample) = guard.samples.pop_front() {
                *slot = (sample * gain).clamp(-1.0, 1.0);
            }
        }
        if guard.samples.is_empty() {
            guard.buffering = true;
        }
        avail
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

    pub fn buffered_ms(&self) -> u32 {
        let Ok(guard) = self.ring.try_lock() else {
            return 0;
        };
        let frames = guard.samples.len() / usize::from(DEFAULT_CHANNELS);
        u32::try_from(frames / 48).unwrap_or(u32::MAX)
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

        // Invoked on the async network receive task (not the real-time CoreAudio callback),
        // so blocking briefly (<5 us) avoids dropping valid LAN packets on momentary lock contention.
        let Ok(mut guard) = self.ring.lock() else {
            self.overflow_drops.fetch_add(1, Ordering::Relaxed);
            return false;
        };

        let mut ok = true;
        if guard.samples.len().saturating_add(samples.len()) > MAX_RX_PLAYBACK_SAMPLES {
            let target_len = RX_PLAYBACK_PREBUFFER_SAMPLES.saturating_sub(samples.len());
            let drop_count = guard.samples.len().saturating_sub(target_len) & !1;
            if drop_count > 0 {
                guard.samples.drain(..drop_count);
            }
            self.overflow_drops.fetch_add(1, Ordering::Relaxed);
            ok = false;
        }
        guard.samples.extend(samples.iter().copied());
        ok
    }

    fn set_gain(&self, gain: f32) {
        self.gain_bits
            .store(gain.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
    }

    fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Ordering::Release);
    }
}

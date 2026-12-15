//! Safe Rust orchestration engine for the AirRelay iOS client.
//!
//! Architecture boundaries:
//! - Reuses `relay-protocol`, `relay-core`, and `relay-transport` (without `mdns-sd`).
//! - Never depends on UI frameworks or platform-specific Apple APIs.
//! - Isolates hot-path microphone frame ingest in a dedicated lock-avoiding `AudioIngestSlot`
//!   so UI snapshot polling never contends with audio capture threads.

#![forbid(unsafe_code)]

use std::{
    collections::{HashMap, VecDeque},
    f32::consts::TAU,
    net::{IpAddr, SocketAddr},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering},
        mpsc::{self, SyncSender, TrySendError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use relay_core::{
    audio::{
        AudioConnectionStatus, AudioPlaybackSink, AudioTelemetryUpdate, compute_stereo_levels,
    },
    denoise::{DenoiseMode, VoiceDenoiser},
    pairing::{
        PairedDeviceRecord, PairedDeviceStore, PairingCodeGenerator, PairingOutcome,
        PairingStateMachine, PairingTarget, PairingTransportEvent, PairingTransportPort,
    },
};
use relay_protocol::{
    ProtocolVersion,
    control::{
        MetadataFrame, MetadataPayload, PeerAudioStateSnapshot, RemoteControlPacket,
        RemoteInputDevice, RemoteOutputDevice, TallyState,
    },
    discovery::{
        DEFAULT_SERVICE_PORT, DeviceId, DeviceKind, DiscoveryAnnouncement, PeerCapabilities,
        TransportHint,
    },
    media::{AudioCodec, DEFAULT_CHANNELS, PCM_SAMPLES_PER_CHANNEL},
    pairing::{DEFAULT_PAIRING_TTL_MS, PairingSignal, PeerFingerprint},
};
use relay_transport::{
    JsonPairedDeviceStore, LanPairingTransport, QuinnAudioTransport, RemoteControlInbound,
    SystemPairingCodeGenerator,
};
use rtrb::{Consumer, Producer, RingBuffer};
use serde::{Deserialize, Serialize};

/// Interleaved stereo `f32` samples per 5 ms frame at 48 kHz (`240 * 2 = 480`).
pub const FRAME_SAMPLES_INTERLEAVED: usize = PCM_SAMPLES_PER_CHANNEL * DEFAULT_CHANNELS as usize;

/// Bounded outbound audio frame queue (`64 * 5 ms = 320 ms` ceiling) so even 100 ms OS capture
/// bursts never drop frames, while real-time 5 ms RemoteIO callbacks stay near-zero depth.
pub const AUDIO_TX_QUEUE_CAPACITY: usize = 64;

/// Maximum samples queued between the real-time callback and the framing worker (160 ms).
const MAX_PENDING_SAMPLES: usize = FRAME_SAMPLES_INTERLEAVED * 32;

/// Bonjour service type string expected by Apple `NWBrowser` / `NWListener` (without `.local.`).
pub const APPLE_BONJOUR_SERVICE_TYPE: &str = "_airrelay._udp";

/// Telemetry staleness timeout when no outbound updates arrive.
const TELEMETRY_STALE_TIMEOUT: Duration = Duration::from_millis(1_000);

/// Startup configuration passed from Swift into `IosAudioEngine`.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct IosCoreConfig {
    pub device_name: String,
    #[serde(default)]
    pub storage_path: String,
    #[serde(default = "default_preferred_port")]
    pub preferred_port: u16,
    #[serde(default = "default_transport_hint")]
    pub transport_hint: String,
    #[serde(default)]
    pub encrypted_transport: bool,
}

fn default_preferred_port() -> u16 {
    DEFAULT_SERVICE_PORT
}

fn default_transport_hint() -> String {
    "wifi".into()
}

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

/// Discovered LAN peer view projected to SwiftUI.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct IosDiscoveredPeerView {
    pub device_id: String,
    pub device_name: String,
    pub device_kind: String,
    pub address: String,
    pub transport_badge: String,
    pub protocol_version: String,
    pub app_version: Option<String>,
    pub compatible: bool,
    pub is_paired: bool,
    pub can_receive_audio: bool,
}

/// Persisted paired device view projected to SwiftUI.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct IosPairedDeviceView {
    pub device_id: String,
    pub display_name: String,
    pub device_kind: String,
    pub address: String,
    pub transport_badge: String,
    pub protocol_version: Option<String>,
    pub app_version: Option<String>,
    pub compatible: bool,
    pub online: bool,
    pub is_streaming_target: bool,
}

/// Active first-time 6-digit numeric comparison pairing prompt projected to SwiftUI.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct IosActivePairingView {
    pub pairing_id: u64,
    pub peer_device_id: String,
    pub peer_name: String,
    pub peer_device_kind: String,
    pub peer_address: String,
    pub code_grouped: String,
    pub local_confirmed: bool,
    pub remote_confirmed: bool,
    pub remaining_seconds: u64,
}

/// Rate-limited outbound microphone streaming metrics projected to SwiftUI.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct IosStreamingStatusView {
    pub active: bool,
    pub target_device_id: Option<String>,
    pub target_device_name: Option<String>,
    pub target_address: Option<String>,
    pub status: String,
    pub codec: Option<String>,
    pub encrypted_transport: bool,
    pub test_tone_enabled: bool,
    pub bitrate_kbps: u16,
    pub level_l: f32,
    pub level_r: f32,
    pub latency_ms: Option<u32>,
    pub measured_bitrate_bps: Option<u64>,
    pub packet_loss_ratio: Option<f32>,
    pub packets_sent: u64,
    pub pushed_frames: u64,
    pub dropped_tx_frames: u64,
    pub reconnect_attempt: Option<u32>,
}

/// Rate-limited incoming PC-to-iPhone audio playback state projected to SwiftUI.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct IosReceivingStatusView {
    pub enabled: bool,
    pub muted: bool,
    pub gain: f32,
    pub active: bool,
    pub source_device_id: Option<String>,
    pub source_device_name: Option<String>,
    pub codec: Option<String>,
    pub level_l: f32,
    pub level_r: f32,
    pub latency_ms: Option<u32>,
    pub measured_bitrate_bps: Option<u64>,
    pub packet_loss_ratio: Option<f32>,
    pub buffer_depth_ms: u32,
    pub packets_received: u64,
    pub overflow_drops: u64,
}

/// Latest authenticated remote microphone (Input Track) control requests received from a paired PC.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct IosRemoteMicControlView {
    pub mic_request_seq: u64,
    pub requested_mic_enabled: Option<bool>,
    pub requested_target_device_id: Option<String>,
    pub input_request_seq: u64,
    pub requested_input_device_id: Option<String>,
}

/// Latest authenticated remote playback (Output Track) control requests received from a paired PC.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct IosRemotePlaybackControlView {
    pub playback_request_seq: u64,
    pub requested_playback_enabled: Option<bool>,
    pub requested_source_device_id: Option<String>,
}

/// Immutable state snapshot returned to Swift on every poll tick.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct IosCoreSnapshot {
    pub local_device_id: String,
    pub local_device_name: String,
    pub service_port: u16,
    pub bonjour_service_type: String,
    pub bonjour_txt_records: HashMap<String, String>,
    pub discovered_peers: Vec<IosDiscoveredPeerView>,
    pub paired_devices: Vec<IosPairedDeviceView>,
    pub active_pairing: Option<IosActivePairingView>,
    pub last_pairing_outcome: Option<String>,
    pub streaming: IosStreamingStatusView,
    pub receiving: IosReceivingStatusView,
    pub remote_mic_control: IosRemoteMicControlView,
    pub remote_playback_control: IosRemotePlaybackControlView,
    pub remote_video_control: IosRemoteVideoControlView,
    pub inbound_tally: TallyState,
    pub last_error: Option<String>,
}

/// Remote video camera ISP & hardware H.264 encoder settings pushed from PC remote control.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct IosRemoteVideoControlView {
    pub video_request_seq: u64,
    pub width: u16,
    pub height: u16,
    pub fps: u16,
    pub bitrate_kbps: u16,
    pub lens_index: Option<u8>,
    pub mirrored: Option<bool>,
    pub zoom_tenths: Option<u16>,
    pub stabilization: Option<bool>,
    /// Incremented on each NDI Zero-Idle `SetVideoSubscription` signal from a paired receiver.
    pub subscription_seq: u64,
    /// Whether the remote receiver is actively consuming video (`false` = pause encoding).
    pub video_subscribed: bool,
    /// Incremented on each PLI `RequestKeyframe` (or subscription resume) to force an IDR frame.
    pub keyframe_request_seq: u64,
}

impl Default for IosRemoteVideoControlView {
    fn default() -> Self {
        Self {
            video_request_seq: 0,
            width: 0,
            height: 0,
            fps: 0,
            bitrate_kbps: 0,
            lens_index: None,
            mirrored: None,
            zoom_tenths: None,
            stabilization: None,
            subscription_seq: 0,
            video_subscribed: true,
            keyframe_request_seq: 0,
        }
    }
}

#[derive(Clone, Debug)]
struct DiscoveredPeerRecord {
    device_id: DeviceId,
    device_name: String,
    device_kind: DeviceKind,
    address: SocketAddr,
    transport_hint: TransportHint,
    protocol_version: ProtocolVersion,
    app_version: Option<String>,
    compatible: bool,
    capabilities: PeerCapabilities,
}

/// Safe Rust coordinator owning pairing, persistence, and QUIC audio streaming for iOS.
pub struct IosAudioEngine {
    local_device_id: DeviceId,
    local_device_name: String,
    local_device_kind: DeviceKind,
    service_port: u16,
    transport_hint: TransportHint,
    pairing_state: PairingStateMachine,
    code_generator: SystemPairingCodeGenerator,
    pairing_transport: LanPairingTransport,
    store: Option<JsonPairedDeviceStore>,
    audio_transport: QuinnAudioTransport,
    ingest_slot: Arc<AudioIngestSlot>,
    receive_slot: Arc<AudioReceiveSlot>,
    discovered: HashMap<String, DiscoveredPeerRecord>,
    streaming_target_device_id: Option<String>,
    streaming_target_addr: Option<SocketAddr>,
    stream_bitrate_kbps: u16,
    encrypted_transport: bool,
    test_tone_stop: Option<Arc<AtomicBool>>,
    test_tone_worker: Option<JoinHandle<()>>,
    last_connection_status: Option<AudioConnectionStatus>,
    last_telemetry: Option<(AudioTelemetryUpdate, Instant)>,
    last_incoming_telemetry: Option<(AudioTelemetryUpdate, Instant)>,
    last_control_seen: HashMap<String, Instant>,
    local_input_devices: Vec<RemoteInputDevice>,
    selected_input_device_id: Option<String>,
    allow_remote_control: bool,
    remote_mic_control: IosRemoteMicControlView,
    remote_playback_control: IosRemotePlaybackControlView,
    remote_video_control: IosRemoteVideoControlView,
    inbound_tally: TallyState,
    last_error: Option<String>,
    pending_pairing_events: Vec<PairingTransportEvent>,
    pending_telemetry: Vec<AudioTelemetryUpdate>,
    pending_control: Vec<RemoteControlInbound>,
    epoch: Instant,
}

impl IosAudioEngine {
    /// Starts the TCP pairing listener and UDP QUIC audio endpoint on a shared service port
    /// using the default `DeviceKind::AppleIos` identity.
    pub fn start(
        config: IosCoreConfig,
        ingest_slot: Arc<AudioIngestSlot>,
        receive_slot: Arc<AudioReceiveSlot>,
    ) -> Result<Self, String> {
        Self::start_with_kind(config, DeviceKind::AppleIos, ingest_slot, receive_slot)
    }

    /// Starts the TCP pairing listener and UDP QUIC audio endpoint on a shared service port
    /// for the specified mobile platform `DeviceKind` (e.g. `AppleIos` or `AndroidPhone`).
    pub fn start_with_kind(
        config: IosCoreConfig,
        device_kind: DeviceKind,
        ingest_slot: Arc<AudioIngestSlot>,
        receive_slot: Arc<AudioReceiveSlot>,
    ) -> Result<Self, String> {
        let default_name = match device_kind {
            DeviceKind::AndroidPhone => "Android",
            DeviceKind::AppleIos => "iPhone",
            _ => "AirRelay Mobile",
        };
        let id_prefix = match device_kind {
            DeviceKind::AndroidPhone => "android",
            DeviceKind::AppleIos => "ios",
            _ => "mobile",
        };
        let trimmed_name = config.device_name.trim();
        let local_device_name = if trimmed_name.is_empty() {
            default_name.to_string()
        } else {
            trimmed_name.to_string()
        };

        let store = if config.storage_path.trim().is_empty() {
            None
        } else {
            Some(JsonPairedDeviceStore::new(config.storage_path.trim()))
        };

        let local_device_id = if let Some(store_ref) = store.as_ref() {
            store_ref
                .load_or_create_local_device_id_with_prefix(id_prefix, &local_device_name)
                .map_err(|err| format!("加载本机设备标识失败：{err}"))?
        } else {
            let mut code_gen = SystemPairingCodeGenerator::new();
            let suffix = code_gen.next_pairing_id().0 as u32;
            DeviceId::new(format!("{id_prefix}-ephemeral-{suffix:08x}"))
                .map_err(|err| format!("生成临时设备标识失败：{err}"))?
        };

        let desired_port = if config.preferred_port >= 1024 || config.preferred_port == 0 {
            config.preferred_port
        } else {
            DEFAULT_SERVICE_PORT
        };

        let pairing_transport = if desired_port == 0 {
            LanPairingTransport::bind_available(DEFAULT_SERVICE_PORT)
                .map_err(|err| format!("启动配对监听失败：{err}"))?
        } else {
            LanPairingTransport::bind_available(desired_port)
                .map_err(|err| format!("启动配对监听失败：{err}"))?
        };
        let service_port = pairing_transport.listen_port();

        let mut pairing_state = PairingStateMachine::default();
        if let Some(store_ref) = store.as_ref()
            && let Ok(records) = store_ref.load()
        {
            pairing_state.load_paired_devices(records);
        }

        let allowed_peers: Vec<DeviceId> = pairing_state
            .paired_devices()
            .iter()
            .map(|rec| rec.device_id.clone())
            .collect();

        let audio_transport = QuinnAudioTransport::start(
            service_port,
            local_device_id.clone(),
            allowed_peers,
            Some(Arc::clone(&receive_slot) as Arc<dyn AudioPlaybackSink>),
        )
        .map_err(|err| format!("启动 QUIC 音频传输失败：{err}"))?;
        audio_transport.set_encrypted_transport(config.encrypted_transport);

        let transport_hint = TransportHint::from_txt_value(&config.transport_hint);
        let transport_hint = if transport_hint == TransportHint::Unknown {
            TransportHint::Wifi
        } else {
            transport_hint
        };

        Ok(Self {
            local_device_id,
            local_device_name,
            local_device_kind: device_kind,
            service_port,
            transport_hint,
            pairing_state,
            code_generator: SystemPairingCodeGenerator::new(),
            pairing_transport,
            store,
            audio_transport,
            ingest_slot,
            receive_slot,
            discovered: HashMap::new(),
            streaming_target_device_id: None,
            streaming_target_addr: None,
            stream_bitrate_kbps: 128,
            encrypted_transport: config.encrypted_transport,
            test_tone_stop: None,
            test_tone_worker: None,
            last_connection_status: None,
            last_telemetry: None,
            last_incoming_telemetry: None,
            last_control_seen: HashMap::new(),
            local_input_devices: Vec::new(),
            selected_input_device_id: None,
            allow_remote_control: true,
            remote_mic_control: IosRemoteMicControlView::default(),
            remote_playback_control: IosRemotePlaybackControlView::default(),
            remote_video_control: IosRemoteVideoControlView::default(),
            inbound_tally: TallyState::default(),
            last_error: None,
            pending_pairing_events: Vec::with_capacity(16),
            pending_telemetry: Vec::with_capacity(16),
            pending_control: Vec::with_capacity(16),
            epoch: Instant::now(),
        })
    }

    pub fn service_port(&self) -> u16 {
        self.service_port
    }

    pub fn local_device_id(&self) -> &DeviceId {
        &self.local_device_id
    }

    fn now_ms(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn persist_paired_devices(&self) {
        if let Some(store) = self.store.as_ref() {
            let _ = store.save(self.pairing_state.paired_devices());
        }
    }

    fn sync_allowed_peers(&self) {
        let allowed = self
            .pairing_state
            .paired_devices()
            .iter()
            .map(|rec| rec.device_id.as_str().to_string());
        self.audio_transport.set_allowed_peers(allowed);
    }

    fn bonjour_txt_records(&self) -> HashMap<String, String> {
        let announcement = DiscoveryAnnouncement {
            protocol_version: ProtocolVersion::CURRENT,
            device_id: self.local_device_id.clone(),
            device_name: self.local_device_name.clone(),
            device_kind: self.local_device_kind,
            listen_port: self.service_port,
            capabilities: PeerCapabilities::AUDIO_SEND
                .with(PeerCapabilities::AUDIO_RECV)
                .with(PeerCapabilities::VIDEO_SEND),
            transport_hint: self.transport_hint,
        };
        announcement
            .to_txt_records()
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect()
    }

    /// Parses Bonjour TXT metadata via `relay-protocol` and updates the discovered LAN peer table.
    pub fn upsert_discovered_peer(
        &mut self,
        host_ip: &str,
        port: u16,
        txt_records: &HashMap<String, String>,
    ) -> Result<(), String> {
        let ip: IpAddr = host_ip
            .trim()
            .parse()
            .map_err(|_| format!("无效的局域网 IP 地址：{host_ip}"))?;
        let announcement = DiscoveryAnnouncement::from_txt_records(
            port,
            txt_records.iter().map(|(k, v)| (k.as_str(), v.as_str())),
        )
        .map_err(|err| format!("mDNS TXT 元数据无效：{err}"))?;

        if announcement.device_id == self.local_device_id {
            return Ok(());
        }

        let address = SocketAddr::new(ip, announcement.listen_port);
        let compatible = ProtocolVersion::CURRENT.is_compatible_with(announcement.protocol_version);

        // Keep paired device IP/port fresh when Bonjour resolves an updated LAN endpoint.
        if self.pairing_state.update_paired_metadata(
            &announcement.device_id,
            &announcement.device_name,
            announcement.device_kind,
            &address.to_string(),
            announcement.transport_hint.badge_label(),
            announcement.capabilities.can_send_video(),
        ) {
            self.persist_paired_devices();
        }

        let app_version = txt_records
            .get("av")
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());

        self.discovered.insert(
            announcement.device_id.as_str().to_string(),
            DiscoveredPeerRecord {
                device_id: announcement.device_id,
                device_name: announcement.device_name,
                device_kind: announcement.device_kind,
                address,
                transport_hint: announcement.transport_hint,
                protocol_version: announcement.protocol_version,
                app_version,
                compatible,
                capabilities: announcement.capabilities,
            },
        );
        self.last_error = None;
        Ok(())
    }

    pub fn remove_discovered_peer(&mut self, device_id: &str) {
        self.discovered.remove(device_id.trim());
    }

    /// Starts first-time numeric comparison pairing with a Bonjour-discovered peer.
    pub fn begin_pairing(&mut self, device_id: &str) -> Result<(), String> {
        let Some(peer) = self.discovered.get(device_id.trim()).cloned() else {
            let msg = "未找到该局域网设备，请先刷新发现列表".to_string();
            self.last_error = Some(msg.clone());
            return Err(msg);
        };
        if !peer.compatible {
            let msg = "对端协议主版本不兼容，请升级两端 AirRelay".to_string();
            self.last_error = Some(msg.clone());
            return Err(msg);
        }
        let target = PairingTarget {
            device_id: peer.device_id,
            device_name: peer.device_name,
            device_kind: peer.device_kind,
            address: peer.address.to_string(),
            transport_badge: peer.transport_hint.badge_label().to_string(),
            has_camera: peer.capabilities.can_send_video(),
        };
        self.begin_pairing_target(target, peer.address)
    }

    /// Starts first-time pairing directly against a user-entered `ip:port` (or `ip`, defaulting to 8899).
    pub fn begin_manual_pairing(&mut self, raw_address: &str) -> Result<(), String> {
        let trimmed = raw_address.trim();
        let addr: SocketAddr = if let Ok(parsed) = trimmed.parse::<SocketAddr>() {
            parsed
        } else if let Ok(ip) = trimmed.parse::<IpAddr>() {
            SocketAddr::new(ip, DEFAULT_SERVICE_PORT)
        } else {
            let msg = format!("地址格式无效（示例 192.168.1.10:8899）：{trimmed}");
            self.last_error = Some(msg.clone());
            return Err(msg);
        };

        let synthetic_id = format!(
            "manual-{}-{}",
            addr.ip().to_string().replace(['.', ':'], "-"),
            addr.port()
        );
        let device_id =
            DeviceId::new(synthetic_id).map_err(|err| format!("生成手动目标标识失败：{err}"))?;
        let target = PairingTarget {
            device_id,
            device_name: format!("PC ({})", addr.ip()),
            device_kind: DeviceKind::WindowsDesktop,
            address: addr.to_string(),
            transport_badge: self.transport_hint.badge_label().to_string(),
            has_camera: false,
        };
        self.begin_pairing_target(target, addr)
    }

    fn begin_pairing_target(
        &mut self,
        target: PairingTarget,
        target_addr: SocketAddr,
    ) -> Result<(), String> {
        let pairing_id = self.code_generator.next_pairing_id();
        let code = self.code_generator.generate_code();
        let now_ms = self.now_ms();

        self.pairing_state
            .begin_pairing(target, pairing_id, code, now_ms, DEFAULT_PAIRING_TTL_MS);

        let signal = PairingSignal::Request {
            protocol_major: ProtocolVersion::CURRENT.major,
            protocol_minor: ProtocolVersion::CURRENT.minor,
            pairing_id: pairing_id.0,
            initiator_id: self.local_device_id.as_str().to_string(),
            initiator_name: self.local_device_name.clone(),
            initiator_kind: self.local_device_kind.as_txt_value().to_string(),
            initiator_service_port: self.service_port,
            transport_badge: self.transport_hint.badge_label().to_string(),
            has_camera: false,
            code_digits: code.as_u32(),
        };

        self.pairing_transport
            .send_signal(target_addr, signal)
            .map_err(|err| {
                let msg = format!("发送配对请求失败：{err}");
                self.last_error = Some(msg.clone());
                msg
            })?;

        self.last_error = None;
        Ok(())
    }

    /// Confirms the active 6-digit pairing code locally and notifies the remote PC.
    pub fn confirm_pairing(&mut self) -> Result<(), String> {
        let Some(active) = self.pairing_state.active().cloned() else {
            let msg = "当前没有待确认的配对请求".to_string();
            self.last_error = Some(msg.clone());
            return Err(msg);
        };
        let target_addr: SocketAddr = active.target.address.parse().map_err(|_| {
            let msg = "对端配对地址无效".to_string();
            self.last_error = Some(msg.clone());
            msg
        })?;

        let my_fp = format!(
            "verified:{}:{}",
            self.local_device_id.as_str(),
            active.pairing_id.0
        );
        self.pairing_transport
            .send_signal(
                target_addr,
                PairingSignal::Decision {
                    pairing_id: active.pairing_id.0,
                    sender_id: self.local_device_id.as_str().to_string(),
                    sender_name: Some(self.local_device_name.clone()),
                    sender_kind: self.local_device_kind.as_txt_value().to_string(),
                    sender_transport_badge: Some(self.transport_hint.badge_label().to_string()),
                    accepted: true,
                    fingerprint: Some(my_fp),
                },
            )
            .map_err(|err| {
                let msg = format!("发送配对确认失败：{err}");
                self.last_error = Some(msg.clone());
                msg
            })?;

        let now_ms = self.now_ms();
        if self
            .pairing_state
            .confirm_local(active.pairing_id, now_ms)
            .is_some()
        {
            self.persist_paired_devices();
            self.sync_allowed_peers();
        }
        self.last_error = None;
        Ok(())
    }

    /// Rejects or cancels the active pairing attempt and notifies the remote PC.
    pub fn reject_pairing(&mut self) {
        let Some(active) = self.pairing_state.active().cloned() else {
            return;
        };
        if let Ok(target_addr) = active.target.address.parse::<SocketAddr>() {
            let _ = self.pairing_transport.send_signal(
                target_addr,
                PairingSignal::Decision {
                    pairing_id: active.pairing_id.0,
                    sender_id: self.local_device_id.as_str().to_string(),
                    sender_name: Some(self.local_device_name.clone()),
                    sender_kind: self.local_device_kind.as_txt_value().to_string(),
                    sender_transport_badge: None,
                    accepted: false,
                    fingerprint: None,
                },
            );
        }
        self.pairing_state.reject(active.pairing_id, "已取消配对");
    }

    /// Revokes a paired PC, stops streaming to it if active, and persists the update.
    pub fn revoke_pairing(&mut self, device_id: &str) -> Result<(), String> {
        let id = DeviceId::new(device_id).map_err(|err| format!("无效的设备 ID：{err}"))?;
        if let Some(removed) = self.pairing_state.revoke_pairing(&id) {
            if self.streaming_target_device_id.as_deref() == Some(id.as_str()) {
                self.stop_mic_stream();
            }
            if let Ok(addr) = removed.address.parse::<SocketAddr>() {
                let _ = self.pairing_transport.send_signal(
                    addr,
                    PairingSignal::Unpaired {
                        sender_id: self.local_device_id.as_str().to_string(),
                    },
                );
            }
            self.persist_paired_devices();
            self.sync_allowed_peers();
        }
        self.last_error = None;
        Ok(())
    }

    /// Starts streaming microphone 48 kHz stereo PCM/Opus frames over QUIC to a paired PC.
    pub fn start_mic_stream(&mut self, device_id: &str) -> Result<(), String> {
        let target_id = device_id.trim();
        let Some(paired) = self
            .pairing_state
            .paired_devices()
            .iter()
            .find(|rec| rec.device_id.as_str() == target_id)
            .cloned()
        else {
            let msg = "目标设备尚未完成配对，无法推流".to_string();
            self.last_error = Some(msg.clone());
            return Err(msg);
        };

        let target_addr: SocketAddr = self
            .discovered
            .get(target_id)
            .map(|peer| peer.address)
            .or_else(|| paired.address.parse::<SocketAddr>().ok())
            .ok_or_else(|| {
                let msg = "无法解析目标电脑的局域网地址".to_string();
                self.last_error = Some(msg.clone());
                msg
            })?;

        self.stop_mic_stream();

        let (tx, rx) = mpsc::sync_channel::<Vec<f32>>(AUDIO_TX_QUEUE_CAPACITY);
        self.ingest_slot.install_sender(tx);
        self.audio_transport
            .set_target_bitrate_bps(u32::from(self.stream_bitrate_kbps) * 1_000);

        if let Err(err) = self.audio_transport.start_sending(target_addr, rx) {
            self.ingest_slot.clear_sender();
            let msg = format!("启动麦克风推流失败：{err}");
            self.last_error = Some(msg.clone());
            return Err(msg);
        }

        self.streaming_target_device_id = Some(paired.device_id.as_str().to_string());
        self.streaming_target_addr = Some(target_addr);
        self.last_connection_status = Some(if self.encrypted_transport {
            AudioConnectionStatus::Connecting
        } else {
            AudioConnectionStatus::Connected {
                codec: if self.stream_bitrate_kbps
                    == relay_protocol::media::HIRES_PCM24_BITRATE_KBPS
                {
                    AudioCodec::PcmI24
                } else if self.stream_bitrate_kbps == 0 {
                    AudioCodec::PcmI16
                } else {
                    AudioCodec::Opus
                },
            }
        });
        self.last_telemetry = None;
        self.last_error = None;
        Ok(())
    }

    /// Stops any active outbound microphone stream immediately.
    pub fn stop_mic_stream(&mut self) {
        self.set_test_tone_enabled(false);
        self.ingest_slot.clear_sender();
        self.audio_transport.stop_sending();
        self.streaming_target_device_id = None;
        self.streaming_target_addr = None;
        self.last_connection_status = None;
        self.last_telemetry = None;
    }

    /// Toggles a built-in 440 Hz stereo sine generator (5 ms cadence) for isolating
    /// microphone capture issues from network/codec/Windows playback issues.
    pub fn set_test_tone_enabled(&mut self, enabled: bool) {
        if let Some(stop) = self.test_tone_stop.take() {
            stop.store(true, Ordering::Release);
        }
        if let Some(worker) = self.test_tone_worker.take() {
            let _ = worker.join();
        }
        if !enabled {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let stop_for_worker = Arc::clone(&stop);
        let slot = Arc::clone(&self.ingest_slot);
        let worker = thread::Builder::new()
            .name("airrelay-ios-test-tone".into())
            .spawn(move || {
                let frame_step = Duration::from_millis(5);
                let mut next_tick = Instant::now() + frame_step;
                let mut phase = 0.0f32;
                let phase_step = TAU * 440.0 / 48_000.0;
                let mut frame = vec![0.0f32; FRAME_SAMPLES_INTERLEAVED];
                while !stop_for_worker.load(Ordering::Acquire) {
                    for i in 0..PCM_SAMPLES_PER_CHANNEL {
                        let s = phase.sin() * 0.25;
                        phase = (phase + phase_step) % TAU;
                        frame[i * 2] = s;
                        frame[i * 2 + 1] = s;
                    }
                    let _ = slot.push_interleaved_f32(&frame);
                    let now = Instant::now();
                    if next_tick > now {
                        thread::sleep(next_tick.saturating_duration_since(now));
                    }
                    next_tick += frame_step;
                    if now.saturating_duration_since(next_tick) > Duration::from_millis(50) {
                        next_tick = now + frame_step;
                    }
                }
            })
            .ok();
        self.test_tone_stop = Some(stop);
        self.test_tone_worker = worker;
    }

    /// Toggles optional QUIC TLS 1.3 encryption for outbound LAN audio streams.
    pub fn set_encrypted_transport(&mut self, enabled: bool) {
        self.encrypted_transport = enabled;
        self.audio_transport.set_encrypted_transport(enabled);
    }

    /// Updates outbound bitrate in kbps (`0` = lossless 16-bit PCM, `HIRES_PCM24_BITRATE_KBPS`
    /// (`2304`) = Hi-Res 24-bit lossless PCM, otherwise 32..=510 kbps Opus).
    pub fn set_bitrate_kbps(&mut self, bitrate_kbps: u16) {
        let normalized = if bitrate_kbps == 0 {
            0
        } else if bitrate_kbps >= relay_protocol::media::HIRES_PCM24_BITRATE_KBPS {
            relay_protocol::media::HIRES_PCM24_BITRATE_KBPS
        } else {
            bitrate_kbps.clamp(32, 510)
        };
        self.stream_bitrate_kbps = normalized;
        self.audio_transport
            .set_target_bitrate_bps(u32::from(normalized) * 1_000);
    }

    /// Enables or disables playing back incoming audio received from paired PCs.
    pub fn set_playback_enabled(&mut self, enabled: bool) {
        self.receive_slot.set_enabled(enabled);
    }

    /// Mutes or unmutes incoming PC audio playback without tearing down the receiver.
    pub fn set_playback_muted(&mut self, muted: bool) {
        self.receive_slot.set_muted(muted);
    }

    /// Adjusts incoming PC audio playback gain (`0.0..=2.0`).
    pub fn set_playback_gain(&mut self, gain: f32) {
        self.receive_slot.set_gain(gain);
    }

    /// Updates the list of local iOS microphone inputs (from `AVAudioSession.availableInputs`)
    /// and the currently selected input ID so paired PCs can inspect and switch them remotely.
    pub fn set_local_input_devices(
        &mut self,
        devices: Vec<RemoteInputDevice>,
        selected_input_id: Option<String>,
    ) {
        self.local_input_devices = devices;
        self.selected_input_device_id = selected_input_id;
    }

    fn build_local_control_snapshot(&self) -> PeerAudioStateSnapshot {
        let playback_enabled = self.receive_slot.is_enabled();
        let sending_ids: Vec<String> = self.streaming_target_device_id.iter().cloned().collect();
        PeerAudioStateSnapshot {
            device_id: self.local_device_id.as_str().to_string(),
            sending_to_device_id: self.streaming_target_device_id.clone(),
            playback_enabled,
            playback_muted: self.receive_slot.is_muted(),
            selected_output_device_ids: if playback_enabled {
                vec!["ios-default".into()]
            } else {
                Vec::new()
            },
            output_devices: vec![RemoteOutputDevice {
                id: "ios-default".into(),
                name: "iPhone 扬声器 / 耳机".into(),
                is_virtual: false,
                is_default: true,
            }],
            capturable_apps: Vec::new(),
            allow_remote_control: self.allow_remote_control,
            stream_bitrate_kbps: self.stream_bitrate_kbps,
            mic_enabled: self.streaming_target_device_id.is_some(),
            selected_input_device_id: self.selected_input_device_id.clone(),
            input_devices: self.local_input_devices.clone(),
            sending_to_device_ids: sending_ids,
            denoise_level: self.ingest_slot.denoise_level(),
        }
    }

    /// Drains non-blocking pairing, control, and telemetry queues and builds an immutable UI snapshot.
    pub fn poll_snapshot(&mut self) -> IosCoreSnapshot {
        let now_ms = self.now_ms();
        let _ = self.pairing_state.tick(now_ms);

        // 1. Drain pairing events from TCP signaling worker.
        self.pending_pairing_events.clear();
        self.pairing_transport
            .poll_events(&mut self.pending_pairing_events);
        let pairing_events: Vec<PairingTransportEvent> =
            self.pending_pairing_events.drain(..).collect();
        let mut pairing_changed = false;
        for event in pairing_events {
            match event {
                PairingTransportEvent::IncomingRequest {
                    pairing_id,
                    target,
                    code,
                } => {
                    self.pairing_state.begin_pairing(
                        target,
                        pairing_id,
                        code,
                        now_ms,
                        DEFAULT_PAIRING_TTL_MS,
                    );
                }
                PairingTransportEvent::RemoteDecision {
                    pairing_id,
                    sender_id,
                    sender_name,
                    sender_kind,
                    sender_transport_badge,
                    accepted,
                    fingerprint,
                } => {
                    self.pairing_state.resolve_active_peer_metadata(
                        pairing_id,
                        sender_id,
                        sender_name,
                        sender_kind,
                        sender_transport_badge,
                    );
                    if accepted {
                        let fp = fingerprint.unwrap_or_else(|| {
                            PeerFingerprint::new(format!("remote-verified:{}", pairing_id.0))
                                .expect("static fingerprint is valid")
                        });
                        if self
                            .pairing_state
                            .confirm_remote(pairing_id, fp, now_ms)
                            .is_some()
                        {
                            pairing_changed = true;
                        }
                    } else {
                        self.pairing_state.reject(pairing_id, "对方已拒绝配对");
                    }
                }
                PairingTransportEvent::RemoteUnpaired { device_id } => {
                    if self.streaming_target_device_id.as_deref() == Some(device_id.as_str()) {
                        self.stop_mic_stream();
                    }
                    if self.pairing_state.revoke_pairing(&device_id).is_some() {
                        pairing_changed = true;
                    }
                }
                PairingTransportEvent::DeliveryFailed { pairing_id, reason } => {
                    self.pairing_state.reject(pairing_id, &reason);
                    self.last_error = Some(reason);
                }
            }
        }
        if pairing_changed {
            self.persist_paired_devices();
            self.sync_allowed_peers();
        }

        // 2. Drain authenticated remote-control packets from paired PCs.
        self.pending_control.clear();
        self.audio_transport
            .poll_control_events(&mut self.pending_control);
        let inbound_controls: Vec<RemoteControlInbound> = self.pending_control.drain(..).collect();
        let control_now = Instant::now();
        for inbound in inbound_controls {
            self.last_control_seen
                .insert(inbound.peer_device_id.clone(), control_now);
            match inbound.packet {
                RemoteControlPacket::QueryState {
                    requester_listen_port,
                }
                | RemoteControlPacket::ToggleCaptureApp {
                    requester_listen_port,
                    ..
                } => {
                    let reply_addr = SocketAddr::new(inbound.peer_addr.ip(), requester_listen_port);
                    let snap = self.build_local_control_snapshot();
                    let _ = self
                        .audio_transport
                        .send_control(reply_addr, RemoteControlPacket::StateSnapshot(snap));
                }
                RemoteControlPacket::ApplyRole {
                    requester_listen_port,
                    want_peer_send,
                    want_peer_play,
                } => {
                    if self.allow_remote_control {
                        self.set_playback_enabled(want_peer_play);
                        self.remote_playback_control.playback_request_seq = self
                            .remote_playback_control
                            .playback_request_seq
                            .wrapping_add(1);
                        self.remote_playback_control.requested_playback_enabled =
                            Some(want_peer_play);
                        self.remote_playback_control.requested_source_device_id =
                            Some(inbound.peer_device_id.clone());

                        self.remote_mic_control.mic_request_seq =
                            self.remote_mic_control.mic_request_seq.wrapping_add(1);
                        self.remote_mic_control.requested_mic_enabled = Some(want_peer_send);
                        self.remote_mic_control.requested_target_device_id =
                            Some(inbound.peer_device_id.clone());
                    }
                    let reply_addr = SocketAddr::new(inbound.peer_addr.ip(), requester_listen_port);
                    let snap = self.build_local_control_snapshot();
                    let _ = self
                        .audio_transport
                        .send_control(reply_addr, RemoteControlPacket::StateSnapshot(snap));
                }
                RemoteControlPacket::SetMicEnabled {
                    requester_listen_port,
                    enabled,
                } => {
                    if self.allow_remote_control {
                        self.remote_mic_control.mic_request_seq =
                            self.remote_mic_control.mic_request_seq.wrapping_add(1);
                        self.remote_mic_control.requested_mic_enabled = Some(enabled);
                        self.remote_mic_control.requested_target_device_id =
                            Some(inbound.peer_device_id.clone());
                    }
                    let reply_addr = SocketAddr::new(inbound.peer_addr.ip(), requester_listen_port);
                    let mut snap = self.build_local_control_snapshot();
                    if self.allow_remote_control {
                        snap.mic_enabled = enabled;
                    }
                    let _ = self
                        .audio_transport
                        .send_control(reply_addr, RemoteControlPacket::StateSnapshot(snap));
                }
                RemoteControlPacket::SetInputDevice {
                    requester_listen_port,
                    device_id,
                } => {
                    if self.allow_remote_control {
                        self.selected_input_device_id = device_id.clone();
                        self.remote_mic_control.input_request_seq =
                            self.remote_mic_control.input_request_seq.wrapping_add(1);
                        self.remote_mic_control.requested_input_device_id = device_id;
                    }
                    let reply_addr = SocketAddr::new(inbound.peer_addr.ip(), requester_listen_port);
                    let snap = self.build_local_control_snapshot();
                    let _ = self
                        .audio_transport
                        .send_control(reply_addr, RemoteControlPacket::StateSnapshot(snap));
                }
                RemoteControlPacket::SetVideoConfig {
                    requester_listen_port,
                    config,
                } => {
                    if self.allow_remote_control {
                        self.remote_video_control.video_request_seq =
                            self.remote_video_control.video_request_seq.wrapping_add(1);
                        self.remote_video_control.width = config.width;
                        self.remote_video_control.height = config.height;
                        self.remote_video_control.fps = config.fps;
                        self.remote_video_control.bitrate_kbps = config.bitrate_kbps;
                        self.remote_video_control.lens_index = config.lens_index;
                        self.remote_video_control.mirrored = config.mirrored;
                        self.remote_video_control.zoom_tenths = config.zoom_tenths;
                        self.remote_video_control.stabilization = config.stabilization;
                    }
                    let reply_addr = SocketAddr::new(inbound.peer_addr.ip(), requester_listen_port);
                    let snap = self.build_local_control_snapshot();
                    let _ = self
                        .audio_transport
                        .send_control(reply_addr, RemoteControlPacket::StateSnapshot(snap));
                }
                RemoteControlPacket::SetOutputDevice {
                    requester_listen_port,
                    device_id,
                } => {
                    if self.allow_remote_control {
                        let want_play = device_id.is_some();
                        self.set_playback_enabled(want_play);
                        self.remote_playback_control.playback_request_seq = self
                            .remote_playback_control
                            .playback_request_seq
                            .wrapping_add(1);
                        self.remote_playback_control.requested_playback_enabled = Some(want_play);
                        self.remote_playback_control.requested_source_device_id =
                            Some(inbound.peer_device_id.clone());
                    }
                    let reply_addr = SocketAddr::new(inbound.peer_addr.ip(), requester_listen_port);
                    let snap = self.build_local_control_snapshot();
                    let _ = self
                        .audio_transport
                        .send_control(reply_addr, RemoteControlPacket::StateSnapshot(snap));
                }
                RemoteControlPacket::SetPlaybackMuted {
                    requester_listen_port,
                    muted,
                } => {
                    if self.allow_remote_control {
                        self.set_playback_muted(muted);
                    }
                    let reply_addr = SocketAddr::new(inbound.peer_addr.ip(), requester_listen_port);
                    let snap = self.build_local_control_snapshot();
                    let _ = self
                        .audio_transport
                        .send_control(reply_addr, RemoteControlPacket::StateSnapshot(snap));
                }
                RemoteControlPacket::SetStreamBitrate {
                    requester_listen_port,
                    bitrate_kbps,
                } => {
                    if self.allow_remote_control {
                        self.set_bitrate_kbps(bitrate_kbps);
                    }
                    let reply_addr = SocketAddr::new(inbound.peer_addr.ip(), requester_listen_port);
                    let snap = self.build_local_control_snapshot();
                    let _ = self
                        .audio_transport
                        .send_control(reply_addr, RemoteControlPacket::StateSnapshot(snap));
                }
                RemoteControlPacket::SetDenoiseLevel {
                    requester_listen_port,
                    level,
                } => {
                    if self.allow_remote_control {
                        self.ingest_slot.set_denoise_level(level);
                    }
                    let reply_addr = SocketAddr::new(inbound.peer_addr.ip(), requester_listen_port);
                    let snap = self.build_local_control_snapshot();
                    let _ = self
                        .audio_transport
                        .send_control(reply_addr, RemoteControlPacket::StateSnapshot(snap));
                }
                RemoteControlPacket::SetTally { tally } => {
                    self.inbound_tally = tally;
                }
                RemoteControlPacket::SetVideoSubscription { active } => {
                    self.remote_video_control.subscription_seq =
                        self.remote_video_control.subscription_seq.wrapping_add(1);
                    self.remote_video_control.video_subscribed = active;
                    if active {
                        self.remote_video_control.keyframe_request_seq = self
                            .remote_video_control
                            .keyframe_request_seq
                            .wrapping_add(1);
                    }
                }
                RemoteControlPacket::RequestKeyframe => {
                    self.remote_video_control.keyframe_request_seq = self
                        .remote_video_control
                        .keyframe_request_seq
                        .wrapping_add(1);
                }
                RemoteControlPacket::Metadata(_) | RemoteControlPacket::StateSnapshot(_) => {}
            }
        }

        // 3. Drain outbound & inbound audio telemetry updates.
        self.pending_telemetry.clear();
        self.audio_transport
            .poll_telemetry(&mut self.pending_telemetry);
        let now = Instant::now();
        for update in self.pending_telemetry.drain(..) {
            if update.is_incoming {
                self.last_incoming_telemetry = Some((update, now));
            } else {
                self.last_connection_status = Some(update.status);
                self.last_telemetry = Some((update, now));
            }
        }

        self.project_snapshot(now_ms, now)
    }

    fn project_snapshot(&self, now_ms: u64, now: Instant) -> IosCoreSnapshot {
        let mut discovered_peers: Vec<IosDiscoveredPeerView> = self
            .discovered
            .values()
            .map(|peer| IosDiscoveredPeerView {
                device_id: peer.device_id.as_str().to_string(),
                device_name: peer.device_name.clone(),
                device_kind: peer.device_kind.as_txt_value().to_string(),
                address: peer.address.to_string(),
                transport_badge: peer.transport_hint.badge_label().to_string(),
                protocol_version: format!(
                    "{}.{}",
                    peer.protocol_version.major, peer.protocol_version.minor
                ),
                app_version: peer.app_version.clone(),
                compatible: peer.compatible,
                is_paired: self.pairing_state.is_paired(&peer.device_id),
                can_receive_audio: peer.capabilities.contains(PeerCapabilities::AUDIO_RECV),
            })
            .collect();
        discovered_peers.sort_by(|a, b| a.device_name.cmp(&b.device_name));

        let fresh_telemetry = self
            .last_telemetry
            .as_ref()
            .filter(|(_, ts)| now.saturating_duration_since(*ts) <= TELEMETRY_STALE_TIMEOUT)
            .map(|(t, _)| t);
        let fresh_incoming_telemetry = self
            .last_incoming_telemetry
            .as_ref()
            .filter(|(_, ts)| now.saturating_duration_since(*ts) <= TELEMETRY_STALE_TIMEOUT)
            .map(|(t, _)| t);
        let effective_status = fresh_telemetry
            .map(|t| t.status)
            .or(self.last_connection_status);
        let outbound_connected = matches!(
            effective_status,
            Some(AudioConnectionStatus::Connected { .. })
        );

        let paired_devices: Vec<IosPairedDeviceView> = self
            .pairing_state
            .paired_devices()
            .iter()
            .map(|rec| {
                let id_str = rec.device_id.as_str();
                let online_peer = self.discovered.get(id_str);
                let effective_kind = online_peer
                    .map(|p| p.device_kind)
                    .filter(|kind| *kind != DeviceKind::Unknown)
                    .unwrap_or(rec.device_kind);
                let is_streaming_target =
                    self.streaming_target_device_id.as_deref() == Some(id_str);
                let sending_connected = is_streaming_target && outbound_connected;
                let receiving_audio = fresh_incoming_telemetry
                    .and_then(|t| t.peer_device_id.as_deref())
                    == Some(id_str);
                let recent_control = self.last_control_seen.get(id_str).is_some_and(|ts| {
                    now.saturating_duration_since(*ts) <= Duration::from_secs(15)
                });
                let is_manual = id_str.starts_with("manual-");
                let online = compute_ios_peer_online(
                    online_peer.is_some(),
                    sending_connected,
                    receiving_audio,
                    recent_control,
                    is_manual,
                );
                IosPairedDeviceView {
                    device_id: id_str.to_string(),
                    display_name: rec.display_name().to_string(),
                    device_kind: effective_kind.as_txt_value().to_string(),
                    address: online_peer
                        .map(|p| p.address.to_string())
                        .unwrap_or_else(|| rec.address.clone()),
                    transport_badge: online_peer
                        .map(|p| p.transport_hint.badge_label().to_string())
                        .unwrap_or_else(|| rec.transport_badge.clone()),
                    protocol_version: online_peer.map(|p| {
                        format!("{}.{}", p.protocol_version.major, p.protocol_version.minor)
                    }),
                    app_version: online_peer.and_then(|p| p.app_version.clone()),
                    compatible: online_peer.map(|p| p.compatible).unwrap_or(true),
                    online,
                    is_streaming_target,
                }
            })
            .collect();

        let active_pairing = self
            .pairing_state
            .active()
            .map(|active| IosActivePairingView {
                pairing_id: active.pairing_id.0,
                peer_device_id: active.target.device_id.as_str().to_string(),
                peer_name: active.target.device_name.clone(),
                peer_device_kind: active.target.device_kind.as_txt_value().to_string(),
                peer_address: active.target.address.clone(),
                code_grouped: active.code.display_grouped(),
                local_confirmed: active.local_confirmed,
                remote_confirmed: active.remote_confirmed,
                remaining_seconds: active.remaining_seconds(now_ms),
            });

        let last_pairing_outcome = self
            .pairing_state
            .last_outcome()
            .map(|outcome| match outcome {
                PairingOutcome::Paired { device_name, .. } => {
                    format!("已与 {device_name} 完成配对")
                }
                PairingOutcome::Rejected {
                    device_name,
                    reason,
                } => format!("与 {device_name} 的配对未完成：{reason}"),
                PairingOutcome::Expired { device_name } => format!("与 {device_name} 的配对已超时"),
            });

        let active = self.streaming_target_device_id.is_some();
        let target_device_name = self.streaming_target_device_id.as_deref().and_then(|id| {
            self.pairing_state
                .paired_devices()
                .iter()
                .find(|r| r.device_id.as_str() == id)
                .map(|r| r.display_name().to_string())
        });

        let (status, codec, reconnect_attempt) = if !active {
            ("idle".to_string(), None, None)
        } else if let Some(st) = effective_status {
            match st {
                AudioConnectionStatus::Idle => ("connecting".to_string(), None, None),
                AudioConnectionStatus::Connecting => ("connecting".to_string(), None, None),
                AudioConnectionStatus::Connected { codec } => (
                    "connected".to_string(),
                    Some(codec_label(codec).to_string()),
                    None,
                ),
                AudioConnectionStatus::Reconnecting { attempt } => {
                    ("reconnecting".to_string(), None, Some(attempt))
                }
                AudioConnectionStatus::RejectedUnpaired => {
                    ("rejected_unpaired".to_string(), None, None)
                }
            }
        } else {
            ("connecting".to_string(), None, None)
        };

        let (local_l, local_r) = self.ingest_slot.levels();
        let streaming = IosStreamingStatusView {
            active,
            target_device_id: self.streaming_target_device_id.clone(),
            target_device_name,
            target_address: self.streaming_target_addr.map(|a| a.to_string()),
            status,
            codec,
            encrypted_transport: self.encrypted_transport,
            test_tone_enabled: self.test_tone_stop.is_some(),
            bitrate_kbps: self.stream_bitrate_kbps,
            level_l: if active {
                fresh_telemetry.map(|t| t.level_l).unwrap_or(local_l)
            } else {
                0.0
            },
            level_r: if active {
                fresh_telemetry.map(|t| t.level_r).unwrap_or(local_r)
            } else {
                0.0
            },
            latency_ms: fresh_telemetry.and_then(|t| t.metrics.latency_ms),
            measured_bitrate_bps: fresh_telemetry.and_then(|t| t.metrics.bitrate_bps),
            packet_loss_ratio: fresh_telemetry.and_then(|t| t.metrics.packet_loss_ratio),
            packets_sent: fresh_telemetry.map(|t| t.metrics.packets_sent).unwrap_or(0),
            pushed_frames: self.ingest_slot.pushed_frames(),
            dropped_tx_frames: self.ingest_slot.dropped_frames(),
            reconnect_attempt,
        };

        let fresh_incoming = self
            .last_incoming_telemetry
            .as_ref()
            .filter(|(_, ts)| now.saturating_duration_since(*ts) <= TELEMETRY_STALE_TIMEOUT)
            .map(|(t, _)| t);

        let rx_source_id = fresh_incoming.and_then(|t| t.peer_device_id.clone());
        let rx_source_name = rx_source_id.as_deref().and_then(|id| {
            self.pairing_state
                .paired_devices()
                .iter()
                .find(|r| r.device_id.as_str() == id)
                .map(|r| r.display_name().to_string())
        });
        let rx_codec = fresh_incoming.and_then(|t| match t.status {
            AudioConnectionStatus::Connected { codec } => Some(codec_label(codec).to_string()),
            _ => None,
        });
        let (rx_local_l, rx_local_r) = self.receive_slot.levels();
        let rx_active = fresh_incoming.is_some();
        let receiving = IosReceivingStatusView {
            enabled: self.receive_slot.is_enabled(),
            muted: self.receive_slot.is_muted(),
            gain: self.receive_slot.gain(),
            active: rx_active,
            source_device_id: rx_source_id,
            source_device_name: rx_source_name,
            codec: rx_codec,
            level_l: if rx_active {
                fresh_incoming.map(|t| t.level_l).unwrap_or(rx_local_l)
            } else {
                0.0
            },
            level_r: if rx_active {
                fresh_incoming.map(|t| t.level_r).unwrap_or(rx_local_r)
            } else {
                0.0
            },
            latency_ms: fresh_incoming.and_then(|t| t.metrics.latency_ms),
            measured_bitrate_bps: fresh_incoming.and_then(|t| t.metrics.bitrate_bps),
            packet_loss_ratio: fresh_incoming.and_then(|t| t.metrics.packet_loss_ratio),
            buffer_depth_ms: self.receive_slot.buffered_ms(),
            packets_received: fresh_incoming
                .map(|t| t.metrics.packets_received)
                .unwrap_or(0),
            overflow_drops: self.receive_slot.overflow_drops(),
        };

        IosCoreSnapshot {
            local_device_id: self.local_device_id.as_str().to_string(),
            local_device_name: self.local_device_name.clone(),
            service_port: self.service_port,
            bonjour_service_type: APPLE_BONJOUR_SERVICE_TYPE.to_string(),
            bonjour_txt_records: self.bonjour_txt_records(),
            discovered_peers,
            paired_devices,
            active_pairing,
            last_pairing_outcome,
            streaming,
            receiving,
            remote_mic_control: self.remote_mic_control.clone(),
            remote_playback_control: self.remote_playback_control.clone(),
            remote_video_control: self.remote_video_control.clone(),
            inbound_tally: self.inbound_tally,
            last_error: self.last_error.clone(),
        }
    }

    pub fn paired_records(&self) -> &[PairedDeviceRecord] {
        self.pairing_state.paired_devices()
    }

    /// Broadcasts a low-frequency `MetadataFrame` over the authenticated QUIC control channel
    /// to all paired peers with a known reachable socket address.
    pub fn push_metadata_to_paired_peers(&self, payload: MetadataPayload) {
        let timestamp_us = self.epoch.elapsed().as_micros() as u64;
        let frame = MetadataFrame {
            timestamp_us,
            payload,
        };
        for record in self.pairing_state.paired_devices() {
            let addr = self
                .discovered
                .get(record.device_id.as_str())
                .map(|p| p.address)
                .or_else(|| record.address.parse().ok());
            if let Some(target_addr) = addr {
                let _ = self
                    .audio_transport
                    .send_control(target_addr, RemoteControlPacket::Metadata(frame.clone()));
            }
        }
    }
}

impl Drop for IosAudioEngine {
    fn drop(&mut self) {
        self.stop_mic_stream();
    }
}

fn compute_ios_peer_online(
    in_bonjour: bool,
    sending_connected: bool,
    receiving_audio: bool,
    recent_control: bool,
    is_manual: bool,
) -> bool {
    in_bonjour || sending_connected || receiving_audio || recent_control || is_manual
}

fn codec_label(codec: AudioCodec) -> &'static str {
    match codec {
        AudioCodec::Opus => "Opus",
        AudioCodec::PcmI16 => "PCM 16-bit",
        AudioCodec::PcmI24 => "Hi-Res PCM 24-bit",
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashMap,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        thread,
        time::{Duration, Instant},
    };

    use relay_core::audio::AudioPlaybackSink;
    use relay_protocol::{
        ProtocolVersion,
        discovery::{DeviceId, DeviceKind, DiscoveryAnnouncement, PeerCapabilities, TransportHint},
    };
    use relay_transport::QuinnAudioTransport;

    use super::{
        AudioIngestSlot, AudioPushOutcome, AudioReceiveSlot, FRAME_SAMPLES_INTERLEAVED,
        IosAudioEngine, IosCoreConfig,
    };

    struct CountingSink {
        frames: Arc<AtomicUsize>,
    }

    impl AudioPlaybackSink for CountingSink {
        fn push_interleaved_stereo(&self, samples: &[f32]) -> bool {
            if !samples.is_empty() {
                self.frames.fetch_add(1, Ordering::Relaxed);
            }
            true
        }

        fn set_gain(&self, _gain: f32) {}

        fn set_muted(&self, _muted: bool) {}
    }

    #[test]
    fn bonjour_txt_upsert_parses_windows_peer_and_ignores_self() {
        let slot = Arc::new(AudioIngestSlot::new());
        let rx_slot = Arc::new(AudioReceiveSlot::new());
        let mut engine = IosAudioEngine::start(
            IosCoreConfig {
                device_name: "Test iPhone".into(),
                storage_path: String::new(),
                preferred_port: 19410,
                transport_hint: "wifi".into(),
                encrypted_transport: false,
            },
            slot,
            rx_slot,
        )
        .expect("iOS engine should start");

        let self_snap = engine.poll_snapshot();
        engine
            .upsert_discovered_peer(
                "192.168.1.50",
                self_snap.service_port,
                &self_snap.bonjour_txt_records,
            )
            .expect("self announcement should be accepted and filtered");
        assert!(engine.poll_snapshot().discovered_peers.is_empty());

        let win_ann = DiscoveryAnnouncement {
            protocol_version: ProtocolVersion::CURRENT,
            device_id: DeviceId::new("win-studio-pc").unwrap(),
            device_name: "Studio PC".into(),
            device_kind: DeviceKind::WindowsDesktop,
            listen_port: 8899,
            capabilities: PeerCapabilities::AUDIO_SEND.with(PeerCapabilities::AUDIO_RECV),
            transport_hint: TransportHint::Ethernet,
        };
        let txt: HashMap<String, String> = win_ann
            .to_txt_records()
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();

        engine
            .upsert_discovered_peer("192.168.1.88", 8899, &txt)
            .expect("windows TXT should parse cleanly");

        let snap = engine.poll_snapshot();
        assert_eq!(snap.discovered_peers.len(), 1);
        assert_eq!(snap.discovered_peers[0].device_id, "win-studio-pc");
        assert_eq!(snap.discovered_peers[0].device_name, "Studio PC");
        assert_eq!(snap.discovered_peers[0].address, "192.168.1.88:8899");
        assert!(snap.discovered_peers[0].compatible);
        assert!(snap.discovered_peers[0].can_receive_audio);

        engine.remove_discovered_peer("win-studio-pc");
        assert!(engine.poll_snapshot().discovered_peers.is_empty());
    }

    #[test]
    fn pairing_and_quic_opus_mic_stream_loopback_end_to_end() {
        let ios_slot = Arc::new(AudioIngestSlot::new());
        let ios_rx_slot = Arc::new(AudioReceiveSlot::new());
        let mut ios = IosAudioEngine::start(
            IosCoreConfig {
                device_name: "iPhone 16 Pro".into(),
                storage_path: String::new(),
                preferred_port: 19450,
                transport_hint: "wifi".into(),
                encrypted_transport: false,
            },
            Arc::clone(&ios_slot),
            ios_rx_slot,
        )
        .expect("iOS engine should start");

        // Second engine simulates the paired Windows peer for pairing handshake.
        let pc_slot = Arc::new(AudioIngestSlot::new());
        let pc_rx_slot = Arc::new(AudioReceiveSlot::new());
        let mut pc = IosAudioEngine::start(
            IosCoreConfig {
                device_name: "Windows PC".into(),
                storage_path: String::new(),
                preferred_port: 19460,
                transport_hint: "ethernet".into(),
                encrypted_transport: false,
            },
            pc_slot,
            pc_rx_slot,
        )
        .expect("simulated PC engine should start");

        let pc_addr = format!("127.0.0.1:{}", pc.service_port());
        ios.begin_manual_pairing(&pc_addr)
            .expect("manual pairing request should send");

        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            let pc_snap = pc.poll_snapshot();
            if pc_snap.active_pairing.is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(
            pc.poll_snapshot().active_pairing.is_some(),
            "PC should receive incoming 6-digit pairing request"
        );

        ios.confirm_pairing().expect("iOS confirm should send");
        pc.confirm_pairing().expect("PC confirm should send");

        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            let ios_snap = ios.poll_snapshot();
            let pc_snap = pc.poll_snapshot();
            if !ios_snap.paired_devices.is_empty() && !pc_snap.paired_devices.is_empty() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }

        let paired_pc = ios
            .poll_snapshot()
            .paired_devices
            .into_iter()
            .next()
            .expect("iOS should have paired PC");
        assert_eq!(paired_pc.device_id, pc.local_device_id().as_str());

        // Now attach a real QUIC receiver sink authorized for this iPhone and stream 5 ms mic frames.
        let received_frames = Arc::new(AtomicUsize::new(0));
        let sink = Arc::new(CountingSink {
            frames: Arc::clone(&received_frames),
        });
        let rx_transport = QuinnAudioTransport::start(
            0,
            DeviceId::new(paired_pc.device_id.clone()).unwrap(),
            vec![ios.local_device_id().clone()],
            Some(sink),
        )
        .expect("QUIC receiver should start");
        let rx_port = rx_transport.local_addr().port();

        // Update discovered address for the paired PC to point to the sink receiver port.
        let rx_ann = DiscoveryAnnouncement {
            protocol_version: ProtocolVersion::CURRENT,
            device_id: DeviceId::new(paired_pc.device_id.clone()).unwrap(),
            device_name: "Windows Receiver".into(),
            device_kind: DeviceKind::WindowsDesktop,
            listen_port: rx_port,
            capabilities: PeerCapabilities::AUDIO_RECV,
            transport_hint: TransportHint::Ethernet,
        };
        let rx_txt: HashMap<String, String> = rx_ann
            .to_txt_records()
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        ios.upsert_discovered_peer("127.0.0.1", rx_port, &rx_txt)
            .expect("receiver address should update");

        ios.start_mic_stream(&paired_pc.device_id)
            .expect("mic stream should start");

        // Push 20 frames (100 ms of 440 Hz stereo sine) using arbitrary chunk sizes to exercise reframing.
        let mut sine_chunk = vec![0.0f32; FRAME_SAMPLES_INTERLEAVED];
        for i in 0..(FRAME_SAMPLES_INTERLEAVED / 2) {
            let sample = (i as f32 * 0.05).sin() * 0.25;
            sine_chunk[i * 2] = sample;
            sine_chunk[i * 2 + 1] = sample;
        }
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline && received_frames.load(Ordering::Relaxed) < 5 {
            let outcome = ios_slot.push_interleaved_f32(&sine_chunk);
            assert!(matches!(
                outcome,
                AudioPushOutcome::Accepted | AudioPushOutcome::DroppedBackpressure
            ));
            let _ = ios.poll_snapshot();
            thread::sleep(Duration::from_millis(6));
        }

        assert!(
            received_frames.load(Ordering::Relaxed) >= 5,
            "PC QUIC receiver should decode streamed iPhone Opus frames"
        );

        let snap = ios.poll_snapshot();
        assert!(snap.streaming.active);
        assert!(snap.streaming.pushed_frames >= 5);

        ios.stop_mic_stream();
        rx_transport.stop();
    }

    #[test]
    fn ingest_slot_preserves_full_100ms_burst_without_truncating_audio() {
        let slot = AudioIngestSlot::new();
        let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<f32>>(64);
        slot.install_sender(tx);

        // Simulate a 100 ms burst (4800 stereo frames = 9600 floats = 20 x 5ms frames).
        let burst = vec![0.25f32; FRAME_SAMPLES_INTERLEAVED * 20];
        let outcome = slot.push_interleaved_f32(&burst);
        assert_eq!(outcome, AudioPushOutcome::Accepted);
        let deadline = Instant::now() + Duration::from_secs(1);
        while slot.pushed_frames() < 20 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(slot.pushed_frames(), 20);
        assert_eq!(slot.dropped_frames(), 0);
        let mut received = 0usize;
        while rx.try_recv().is_ok() {
            received += 1;
        }
        assert_eq!(received, 20);
    }

    #[test]
    fn ingest_slot_discards_partial_audio_when_stream_restarts() {
        let slot = AudioIngestSlot::new();
        let (old_tx, _old_rx) = std::sync::mpsc::sync_channel(4);
        slot.install_sender(old_tx);
        assert_eq!(
            slot.push_interleaved_f32(&vec![0.75; FRAME_SAMPLES_INTERLEAVED / 2]),
            AudioPushOutcome::Accepted
        );
        slot.clear_sender();

        let (new_tx, new_rx) = std::sync::mpsc::sync_channel(4);
        slot.install_sender(new_tx);
        assert_eq!(
            slot.push_interleaved_f32(&vec![0.25; FRAME_SAMPLES_INTERLEAVED]),
            AudioPushOutcome::Accepted
        );
        let frame = new_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(frame.len(), FRAME_SAMPLES_INTERLEAVED);
        assert!(frame.iter().all(|&sample| sample == 0.25));
    }

    #[test]
    fn receive_slot_prebuffers_scales_gain_and_pulls_pc_audio_nonblocking() {
        let rx_slot = AudioReceiveSlot::new();
        rx_slot.set_enabled(true);
        rx_slot.set_gain(0.5);

        let frame = vec![0.8f32; FRAME_SAMPLES_INTERLEAVED];
        // Push 3 frames (15 ms) -> still pre-buffering, pull yields silence.
        for _ in 0..3 {
            assert!(rx_slot.push_interleaved_stereo(&frame));
        }
        let mut out = vec![0.0f32; FRAME_SAMPLES_INTERLEAVED];
        assert_eq!(rx_slot.pull_interleaved_f32(&mut out), 0);

        // 4th frame reaches 20 ms pre-buffer -> pull emits scaled 0.4 samples cleanly.
        assert!(rx_slot.push_interleaved_stereo(&frame));
        assert_eq!(
            rx_slot.pull_interleaved_f32(&mut out),
            FRAME_SAMPLES_INTERLEAVED
        );
        assert!((out[0] - 0.4).abs() < 1e-4);

        // Muting outputs zero while continuing to drain the ring buffer.
        rx_slot.set_muted(true);
        assert_eq!(
            rx_slot.pull_interleaved_f32(&mut out),
            FRAME_SAMPLES_INTERLEAVED
        );
        assert!(out.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn set_bitrate_preserves_hires_24bit_lossless_and_standard_pcm() {
        let slot = Arc::new(AudioIngestSlot::new());
        let rx_slot = Arc::new(AudioReceiveSlot::new());
        let mut engine = IosAudioEngine::start(
            IosCoreConfig {
                device_name: "HiRes Test iPhone".into(),
                storage_path: String::new(),
                preferred_port: 19475,
                transport_hint: "wifi".into(),
                encrypted_transport: false,
            },
            slot,
            rx_slot,
        )
        .expect("iOS engine should start");

        engine.set_bitrate_kbps(relay_protocol::media::HIRES_PCM24_BITRATE_KBPS);
        assert_eq!(
            engine.poll_snapshot().streaming.bitrate_kbps,
            relay_protocol::media::HIRES_PCM24_BITRATE_KBPS
        );

        engine.set_bitrate_kbps(0);
        assert_eq!(engine.poll_snapshot().streaming.bitrate_kbps, 0);

        engine.set_bitrate_kbps(320);
        assert_eq!(engine.poll_snapshot().streaming.bitrate_kbps, 320);
    }

    #[test]
    fn paired_peer_remains_online_from_live_stream_or_control_without_bonjour() {
        assert!(!super::compute_ios_peer_online(
            false, false, false, false, false
        ));
        assert!(super::compute_ios_peer_online(
            false, true, false, false, false
        ));
        assert!(super::compute_ios_peer_online(
            false, false, true, false, false
        ));
        assert!(super::compute_ios_peer_online(
            false, false, false, true, false
        ));
        assert!(super::compute_ios_peer_online(
            false, false, false, false, true
        ));
        assert!(super::compute_ios_peer_online(
            true, false, false, false, false
        ));
    }
}

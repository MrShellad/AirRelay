//! Application orchestration bridge wiring `relay-windows` (per-app WASAPI Process Loopback
//! + playback) and `relay-transport` (`QuinnAudioTransport`) into desktop `MediaUiState`.
//!
//! Supports selecting multiple whitelisted applications simultaneously (toggle on/off),
//! mixing their 48 kHz stereo 5 ms PCM frames with soft limiting, and streaming over QUIC.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    f32::consts::TAU,
    net::SocketAddr,
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use gpui::{Image, ImageFormat};
use relay_core::{
    audio::{
        AudioCaptureTarget, AudioConnectionStatus, AudioOutputDeviceEntry, AudioPlaybackSink,
        AudioProcessEntry, AudioTelemetryUpdate, apply_master_bus_dsp, compute_stereo_levels,
        detect_acoustic_ping_latency, generate_acoustic_ping_chirp,
    },
    denoise::{DenoiseMode, VoiceDenoiser},
};
use relay_protocol::{
    control::{
        MetadataFrame, PeerAudioRole, PeerAudioStateSnapshot, RemoteAppSource, RemoteControlPacket,
        RemoteOutputDevice, TallyState,
    },
    discovery::DeviceId,
    media::{
        DEFAULT_CHANNELS, DEFAULT_SAMPLE_RATE_HZ, PCM_FRAME_DURATION_MS, PCM_SAMPLES_PER_CHANNEL,
    },
};
use relay_transport::{QuinnAudioTransport, RemoteControlInbound};
use relay_windows::{WasapiAudioPlayback, WasapiLoopbackCapture, record_default_mic_for_ping};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::view_model::{
    AudioPipelineDebug, AudioSourceEntry, AudioSourceKind, ChannelMode, LatencyPingStatus,
    MediaUiState, MixerTab,
};

const TELEMETRY_STALE_TIMEOUT: Duration = Duration::from_millis(350);
const MIXED_FRAME_QUEUE_CAPACITY: usize = 32;
/// Maximum buffered 5 ms frames per capture channel (8 * 5 ms = 40 ms ceiling) so
/// Windows 15.6 ms timer bursts are mixed chronologically without dropping frames.
const MAX_CHANNEL_QUEUE_FRAMES: usize = 8;
const FRAME_SAMPLES_INTERLEAVED: usize = PCM_SAMPLES_PER_CHANNEL * DEFAULT_CHANNELS as usize;
const REMOTE_MIX_SAMPLES_PER_MS: usize = 48 * DEFAULT_CHANNELS as usize;
/// 200 ms lock-free sample ring buffer between QUIC audio receive and the local 5 ms mixer clock.
const REMOTE_MIX_RING_SAMPLES: usize = REMOTE_MIX_SAMPLES_PER_MS * 200;
/// 20 ms pre-buffer hysteresis absorbs cross-PC clock drift & Wi-Fi jitter without 5 ms silence holes.
const REMOTE_MIX_PREBUFFER_SAMPLES: usize = REMOTE_MIX_SAMPLES_PER_MS * 20;
/// 60 ms high-water threshold before applying a 2 ms crossfaded drift trim back to 25 ms.
const REMOTE_MIX_HIGH_WATER_SAMPLES: usize = REMOTE_MIX_SAMPLES_PER_MS * 60;
const REMOTE_MIX_TRIM_TARGET_SAMPLES: usize = REMOTE_MIX_SAMPLES_PER_MS * 25;
/// 2 ms linear crossfade / fade-in window (`96` stereo frames = `192` samples).
const REMOTE_MIX_CROSSFADE_SAMPLES: usize = REMOTE_MIX_SAMPLES_PER_MS * 2;
/// Per-5ms-tick release decay factor (~100 ms half-life) so 10-20 ms WASAPI packet intervals
/// do not collapse the level meter between packets while silence still drops smoothly to zero.
const METER_RELEASE_DECAY_PER_TICK: f32 = 0.965;
const METER_SILENCE_FLOOR: f32 = 0.0005;

/// Lock-free per-app volume, mute, mono-sum, routing flags, and live output level shared with the 5 ms mixer thread.
struct AppMixControl {
    gain_bits: AtomicU32,
    muted: AtomicBool,
    mono_sum: AtomicBool,
    route_vmic: AtomicBool,
    route_phone: AtomicBool,
    level_bits: AtomicU32,
}

impl AppMixControl {
    fn new(gain: f32, muted: bool, mono_sum: bool, route_vmic: bool, route_phone: bool) -> Self {
        Self {
            gain_bits: AtomicU32::new(gain.clamp(0.0, 2.0).to_bits()),
            muted: AtomicBool::new(muted),
            mono_sum: AtomicBool::new(mono_sum),
            route_vmic: AtomicBool::new(route_vmic),
            route_phone: AtomicBool::new(route_phone),
            level_bits: AtomicU32::new(0.0f32.to_bits()),
        }
    }

    fn set(&self, gain: f32, muted: bool, mono_sum: bool, route_vmic: bool, route_phone: bool) {
        self.gain_bits
            .store(gain.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
        self.muted.store(muted, Ordering::Relaxed);
        self.mono_sum.store(mono_sum, Ordering::Relaxed);
        self.route_vmic.store(route_vmic, Ordering::Relaxed);
        self.route_phone.store(route_phone, Ordering::Relaxed);
    }

    fn effective_gain(&self) -> f32 {
        if self.muted.load(Ordering::Relaxed) {
            0.0
        } else {
            f32::from_bits(self.gain_bits.load(Ordering::Relaxed))
        }
    }

    fn is_mono_sum(&self) -> bool {
        self.mono_sum.load(Ordering::Relaxed)
    }

    fn routes(&self) -> (bool, bool) {
        (
            self.route_vmic.load(Ordering::Relaxed),
            self.route_phone.load(Ordering::Relaxed),
        )
    }

    fn set_level(&self, level: f32) {
        self.level_bits
            .store(level.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    fn level(&self) -> f32 {
        f32::from_bits(self.level_bits.load(Ordering::Relaxed))
    }
}

/// Lock-free per-peer routing and DSP controls for an incoming remote device stream.
struct RemotePeerTrackControl {
    gain_bits: AtomicU32,
    muted: AtomicBool,
    mono_sum: AtomicBool,
    monitor_enabled: AtomicBool,
    route_to_master: AtomicBool,
}

impl RemotePeerTrackControl {
    fn new_muted() -> Self {
        Self {
            gain_bits: AtomicU32::new(1.0f32.to_bits()),
            muted: AtomicBool::new(true),
            mono_sum: AtomicBool::new(false),
            monitor_enabled: AtomicBool::new(false),
            route_to_master: AtomicBool::new(false),
        }
    }

    fn set(
        &self,
        gain: f32,
        muted: bool,
        mono_sum: bool,
        monitor_enabled: bool,
        route_to_master: bool,
    ) {
        self.gain_bits
            .store(gain.clamp(0.0, 2.0).to_bits(), Ordering::Relaxed);
        self.muted.store(muted, Ordering::Relaxed);
        self.mono_sum.store(mono_sum, Ordering::Relaxed);
        self.monitor_enabled
            .store(monitor_enabled, Ordering::Relaxed);
        self.route_to_master
            .store(route_to_master, Ordering::Relaxed);
    }

    fn snapshot(&self) -> (f32, bool, bool, bool, bool) {
        (
            f32::from_bits(self.gain_bits.load(Ordering::Relaxed)),
            self.muted.load(Ordering::Relaxed),
            self.mono_sum.load(Ordering::Relaxed),
            self.monitor_enabled.load(Ordering::Relaxed),
            self.route_to_master.load(Ordering::Relaxed),
        )
    }
}

/// Lock-free master bus settings shared with the multi-peer remote mixer.
struct RemoteMasterBusControl {
    master_gain_bits: AtomicU32,
    master_muted: AtomicBool,
    master_limiter: AtomicBool,
    vmic_enabled: AtomicBool,
}

impl RemoteMasterBusControl {
    fn new() -> Self {
        Self {
            master_gain_bits: AtomicU32::new(1.0f32.to_bits()),
            master_muted: AtomicBool::new(false),
            master_limiter: AtomicBool::new(true),
            vmic_enabled: AtomicBool::new(true),
        }
    }

    fn sync(&self, ui: &MediaUiState) {
        let master_gain = (f32::from(ui.master_bus.gain) / 100.0).clamp(0.0, 2.0);
        self.master_gain_bits
            .store(master_gain.to_bits(), Ordering::Relaxed);
        self.master_muted
            .store(ui.master_bus.muted, Ordering::Relaxed);
        self.master_limiter
            .store(ui.master_bus.limiter_enabled, Ordering::Relaxed);
        self.vmic_enabled.store(
            ui.vmic_enabled && ui.master_bus.local_enabled,
            Ordering::Relaxed,
        );
    }

    fn snapshot(&self) -> (f32, bool, bool, bool) {
        (
            f32::from_bits(self.master_gain_bits.load(Ordering::Relaxed)),
            self.master_muted.load(Ordering::Relaxed),
            self.master_limiter.load(Ordering::Relaxed),
            self.vmic_enabled.load(Ordering::Relaxed),
        )
    }
}

struct RemotePeerEntry {
    channel: Arc<RemoteMixChannel>,
    control: Arc<RemotePeerTrackControl>,
}

/// Multi-device remote audio mixer giving every connected peer an isolated 200 ms ring buffer
/// and independent gain/mute/solo/monitor/master routing so N peers sum cleanly on one 5 ms clock.
struct RemotePeerMixer {
    peers: RwLock<HashMap<String, Arc<RemotePeerEntry>>>,
    master: RemoteMasterBusControl,
}

impl RemotePeerMixer {
    fn new() -> Self {
        Self {
            peers: RwLock::new(HashMap::new()),
            master: RemoteMasterBusControl::new(),
        }
    }

    fn get_or_insert_peer(&self, peer_device_id: &str) -> Option<Arc<RemotePeerEntry>> {
        if let Ok(read) = self.peers.read()
            && let Some(entry) = read.get(peer_device_id)
        {
            return Some(Arc::clone(entry));
        }
        let mut write = self.peers.write().ok()?;
        let entry = write.entry(peer_device_id.to_string()).or_insert_with(|| {
            Arc::new(RemotePeerEntry {
                channel: Arc::new(RemoteMixChannel::new()),
                control: Arc::new(RemotePeerTrackControl::new_muted()),
            })
        });
        Some(Arc::clone(entry))
    }

    fn push_peer_samples(&self, peer_device_id: &str, samples: &[f32]) -> bool {
        let Some(entry) = self.get_or_insert_peer(peer_device_id) else {
            return false;
        };
        entry.channel.push(samples)
    }

    fn sync_from_ui(&self, ui: &MediaUiState) {
        self.master.sync(ui);
        let any_solo = ui.any_solo();
        let mut seen_peers: HashSet<String> = HashSet::new();

        for track in &ui.mixer_tracks {
            if track.kind != AudioSourceKind::PhoneMicrophone {
                continue;
            }
            let peer_id = track
                .source_id
                .strip_suffix("-mic")
                .unwrap_or(&track.source_id);
            seen_peers.insert(peer_id.to_string());
            if let Some(entry) = self.get_or_insert_peer(peer_id) {
                let eff_muted = track.muted || (any_solo && !track.solo);
                let gain = (f32::from(track.gain) / 100.0).clamp(0.0, 2.0);
                let mono_sum = track.channel_mode == ChannelMode::MonoSum;
                let monitor_on = track.monitoring && !eff_muted;
                let master_on = track.route.feeds_virtual_mic() && !eff_muted;
                entry
                    .control
                    .set(gain, eff_muted, mono_sum, monitor_on, master_on);
                let local_denoise = if ui.force_controller_denoise {
                    track.denoise.as_u8()
                } else {
                    0
                };
                entry.channel.set_local_denoise_level(local_denoise);
            }
        }

        if let Ok(read) = self.peers.read() {
            for (peer_id, entry) in read.iter() {
                if !seen_peers.contains(peer_id) {
                    entry.control.set(1.0, true, false, false, false);
                    entry.channel.set_local_denoise_level(0);
                }
            }
        }
    }

    fn drain_reset_all(&self) {
        if let Ok(read) = self.peers.read() {
            for entry in read.values() {
                entry.channel.drain_reset();
            }
        }
    }

    fn debug_stats(&self) -> RemoteMixDebugStats {
        let mut agg = RemoteMixDebugStats::default();
        if let Ok(read) = self.peers.read() {
            for entry in read.values() {
                let s = entry.channel.debug_stats();
                agg.fill_ms = agg.fill_ms.max(s.fill_ms);
                agg.underruns = agg.underruns.saturating_add(s.underruns);
                agg.trims = agg.trims.saturating_add(s.trims);
                agg.overflows = agg.overflows.saturating_add(s.overflows);
            }
        }
        agg
    }

    /// Pulls one 5 ms frame from EVERY active remote peer and sums them simultaneously into
    /// `dst_master` and `dst_monitor` according to each peer's independent fader/mute/routing.
    fn mix_all_peers_into(
        &self,
        dst_master: &mut [f32],
        dst_monitor: &mut [f32],
        states: &mut HashMap<String, RemoteMixConsumerState>,
    ) -> (bool, bool) {
        let snapshot: Vec<(String, Arc<RemotePeerEntry>)> = match self.peers.read() {
            Ok(read) => read
                .iter()
                .map(|(k, v)| (k.clone(), Arc::clone(v)))
                .collect(),
            Err(_) => return (false, false),
        };
        if snapshot.is_empty() {
            return (false, false);
        }

        let (_, master_muted, _, vmic_enabled) = self.master.snapshot();
        let mut any_master = false;
        let mut any_monitor = false;
        let mut peer_buf = [0.0f32; FRAME_SAMPLES_INTERLEAVED];

        for (peer_id, entry) in snapshot {
            peer_buf.fill(0.0);
            let state = states.entry(peer_id).or_default();
            if !entry.channel.mix_next_frame(&mut peer_buf, state) {
                continue;
            }
            let local_denoise = DenoiseMode::from_u8(entry.channel.local_denoise_level());
            if local_denoise != DenoiseMode::Off {
                state.denoiser.set_mode(local_denoise);
                state.denoiser.process_interleaved(&mut peer_buf);
            }
            if master_muted {
                continue;
            }
            let (gain, muted, mono_sum, monitor_on, master_on) = entry.control.snapshot();
            if muted || gain <= 0.0 {
                continue;
            }
            if monitor_on {
                accumulate_frame(dst_monitor, &peer_buf, gain, mono_sum);
                any_monitor = true;
            }
            if master_on && vmic_enabled {
                accumulate_frame(dst_master, &peer_buf, gain, mono_sum);
                any_master = true;
            }
        }

        (any_master, any_monitor)
    }
}

type MasterSinkList = Arc<Mutex<Vec<(String, Arc<WasapiAudioPlayback>)>>>;
type QuicOutboundList = Arc<Mutex<Vec<(String, SocketAddr, SyncSender<Vec<f32>>)>>>;

/// Lock-free diagnostic counters for the remote-to-local mixer resync buffer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct RemoteMixDebugStats {
    fill_ms: u32,
    underruns: u64,
    trims: u64,
    overflows: u64,
}

/// Consumer-side smoothing state kept exclusively on the mixer thread.
struct RemoteMixConsumerState {
    buffering: bool,
    last_output: [f32; 2],
    consecutive_empty: usize,
    fade_in_active: bool,
    fade_in_pos: usize,
    crossfade_tail: Vec<f32>,
    crossfade_pos: usize,
    denoiser: VoiceDenoiser,
}

impl Default for RemoteMixConsumerState {
    fn default() -> Self {
        Self {
            buffering: true,
            last_output: [0.0; 2],
            consecutive_empty: 0,
            fade_in_active: false,
            fade_in_pos: 0,
            crossfade_tail: Vec::with_capacity(REMOTE_MIX_CROSSFADE_SAMPLES),
            crossfade_pos: 0,
            denoiser: VoiceDenoiser::new(DEFAULT_SAMPLE_RATE_HZ, DEFAULT_CHANNELS),
        }
    }
}

/// Lock-free SPSC sample ring buffer bridging asynchronous remote QUIC audio frames into the
/// local 1.0x mixer clock. Producer and consumer hold separate mutexes so the QUIC receive task
/// and the mixer thread never contend with each other.
struct RemoteMixChannel {
    producer: Mutex<Producer<f32>>,
    consumer: Mutex<Consumer<f32>>,
    fill_ms: AtomicU32,
    underruns: AtomicU64,
    trims: AtomicU64,
    overflows: AtomicU64,
    local_denoise_level: AtomicU8,
}

impl RemoteMixChannel {
    fn new() -> Self {
        let (producer, consumer) = RingBuffer::<f32>::new(REMOTE_MIX_RING_SAMPLES);
        Self {
            producer: Mutex::new(producer),
            consumer: Mutex::new(consumer),
            fill_ms: AtomicU32::new(0),
            underruns: AtomicU64::new(0),
            trims: AtomicU64::new(0),
            overflows: AtomicU64::new(0),
            local_denoise_level: AtomicU8::new(0),
        }
    }

    fn set_local_denoise_level(&self, level: u8) {
        self.local_denoise_level
            .store(DenoiseMode::from_u8(level).as_u8(), Ordering::Relaxed);
    }

    fn local_denoise_level(&self) -> u8 {
        self.local_denoise_level.load(Ordering::Relaxed)
    }

    fn push(&self, samples: &[f32]) -> bool {
        let Ok(mut prod) = self.producer.lock() else {
            return false;
        };
        // Never write a partial frame or split an L/R stereo pair on overflow.
        if prod.slots() < samples.len() {
            self.overflows.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        for &s in samples {
            if prod.push(s).is_err() {
                self.overflows.fetch_add(1, Ordering::Relaxed);
                return false;
            }
        }
        true
    }

    /// Discards any stale samples before a freshly started mixer thread begins pre-buffering.
    fn drain_reset(&self) {
        if let Ok(mut cons) = self.consumer.lock() {
            while cons.pop().is_ok() {}
        }
        self.fill_ms.store(0, Ordering::Relaxed);
    }

    /// Sums one 5 ms stereo frame from the lock-free ring buffer into `dst`, applying:
    /// - 20 ms pre-buffer hysteresis to absorb cross-PC clock differences & jitter,
    /// - 2 ms linear crossfade when trimming high-water clock drift,
    /// - smooth exponential fade-out on underrun and 2 ms fade-in on recovery.
    fn mix_next_frame(&self, dst: &mut [f32], state: &mut RemoteMixConsumerState) -> bool {
        let Ok(mut cons) = self.consumer.lock() else {
            return false;
        };
        let channels = usize::from(DEFAULT_CHANNELS);

        // Trim high-water clock drift with a 2 ms crossfade tail instead of a hard cut.
        let current_slots = cons.slots();
        if current_slots > REMOTE_MIX_HIGH_WATER_SAMPLES {
            state.crossfade_tail.clear();
            for _ in 0..REMOTE_MIX_CROSSFADE_SAMPLES {
                match cons.pop() {
                    Ok(s) => state.crossfade_tail.push(s),
                    Err(_) => break,
                }
            }
            state.crossfade_pos = 0;
            let remaining = cons.slots();
            if remaining > REMOTE_MIX_TRIM_TARGET_SAMPLES {
                let excess = (remaining - REMOTE_MIX_TRIM_TARGET_SAMPLES) & !1;
                for _ in 0..excess {
                    let _ = cons.pop();
                }
            }
            self.trims.fetch_add(1, Ordering::Relaxed);
        }

        let fill_ms = (cons.slots() / REMOTE_MIX_SAMPLES_PER_MS.max(1)) as u32;
        self.fill_ms.store(fill_ms, Ordering::Relaxed);

        if state.buffering {
            if cons.slots() >= REMOTE_MIX_PREBUFFER_SAMPLES {
                state.buffering = false;
                state.consecutive_empty = 0;
                state.fade_in_active = true;
                state.fade_in_pos = 0;
            } else {
                return false;
            }
        }

        let mut had_underrun = false;
        for (idx, out) in dst.iter_mut().enumerate() {
            let ch = idx % channels;
            let sample = match cons.pop() {
                Ok(mut s) => {
                    state.consecutive_empty = 0;
                    if state.crossfade_pos < state.crossfade_tail.len() {
                        let denom = (state.crossfade_tail.len() / channels).max(1) as f32;
                        let t = ((state.crossfade_pos / channels) as f32 / denom).clamp(0.0, 1.0);
                        s = state.crossfade_tail[state.crossfade_pos] * (1.0 - t) + s * t;
                        state.crossfade_pos += 1;
                        if state.crossfade_pos >= state.crossfade_tail.len() {
                            state.crossfade_tail.clear();
                            state.crossfade_pos = 0;
                        }
                    }
                    if state.fade_in_active {
                        let denom = (REMOTE_MIX_CROSSFADE_SAMPLES / channels).max(1) as f32;
                        let t = ((state.fade_in_pos / channels) as f32 / denom).clamp(0.0, 1.0);
                        s *= t;
                        state.fade_in_pos += 1;
                        if state.fade_in_pos >= REMOTE_MIX_CROSSFADE_SAMPLES {
                            state.fade_in_active = false;
                            state.fade_in_pos = 0;
                        }
                    }
                    state.last_output[ch] = s;
                    s
                }
                Err(_) => {
                    had_underrun = true;
                    state.consecutive_empty += 1;
                    state.last_output[ch] *= 0.92;
                    if state.last_output[ch].abs() < 1e-5 {
                        state.last_output[ch] = 0.0;
                    }
                    state.last_output[ch]
                }
            };
            *out += sample;
        }

        if had_underrun {
            self.underruns.fetch_add(1, Ordering::Relaxed);
        }
        if state.consecutive_empty >= FRAME_SAMPLES_INTERLEAVED {
            state.buffering = true;
            state.consecutive_empty = 0;
        }
        true
    }

    fn debug_stats(&self) -> RemoteMixDebugStats {
        RemoteMixDebugStats {
            fill_ms: self.fill_ms.load(Ordering::Relaxed),
            underruns: self.underruns.load(Ordering::Relaxed),
            trims: self.trims.load(Ordering::Relaxed),
            overflows: self.overflows.load(Ordering::Relaxed),
        }
    }
}

/// Peer-tagged playback sink pushing every remote sender into its own isolated ring buffer
/// inside `RemotePeerMixer` so concurrent devices mix cleanly on one 5 ms clock.
struct CompositeRemoteSink {
    monitor_sink: Option<Arc<WasapiAudioPlayback>>,
    remote_peer_mixer: Arc<RemotePeerMixer>,
}

impl AudioPlaybackSink for CompositeRemoteSink {
    fn push_interleaved_stereo(&self, samples: &[f32]) -> bool {
        self.remote_peer_mixer
            .push_peer_samples("default-remote", samples)
    }

    fn push_peer_interleaved_stereo(&self, peer_device_id: &str, samples: &[f32]) -> bool {
        self.remote_peer_mixer
            .push_peer_samples(peer_device_id, samples)
    }

    fn set_gain(&self, gain: f32) {
        if let Some(monitor) = self.monitor_sink.as_ref() {
            monitor.set_gain(gain);
        }
    }

    fn set_muted(&self, muted: bool) {
        if let Some(monitor) = self.monitor_sink.as_ref() {
            monitor.set_muted(muted);
        }
    }
}

/// Standalone 5 ms multi-peer remote mixer clock used whenever local Windows app capture
/// (`ActiveMultiAppMixer`) is idle, so multiple remote devices still sum simultaneously.
fn run_standalone_remote_mixer(
    remote_peer_mixer: Arc<RemotePeerMixer>,
    monitor_sink: Option<Arc<WasapiAudioPlayback>>,
    master_sinks_slot: MasterSinkList,
    mixer_active: Arc<AtomicBool>,
    stop_flag: Arc<AtomicBool>,
) {
    let frame_step = Duration::from_millis(u64::from(PCM_FRAME_DURATION_MS));
    let mut next_emit = Instant::now() + frame_step;
    let mut states: HashMap<String, RemoteMixConsumerState> = HashMap::new();
    let mut mixed_master = vec![0.0f32; FRAME_SAMPLES_INTERLEAVED];
    let mut mixed_monitor = vec![0.0f32; FRAME_SAMPLES_INTERLEAVED];

    while !stop_flag.load(Ordering::Acquire) {
        if mixer_active.load(Ordering::Acquire) {
            states.clear();
            thread::sleep(Duration::from_millis(10));
            next_emit = Instant::now() + frame_step;
            continue;
        }

        let now = Instant::now();
        if next_emit > now {
            thread::sleep(next_emit.saturating_duration_since(now));
        }
        let now = Instant::now();
        let mut ticks = 0u32;
        while next_emit <= now && ticks < 2 {
            next_emit += frame_step;
            ticks += 1;

            if mixer_active.load(Ordering::Acquire) {
                break;
            }

            mixed_master.fill(0.0);
            mixed_monitor.fill(0.0);
            let (any_master, any_monitor) = remote_peer_mixer.mix_all_peers_into(
                &mut mixed_master,
                &mut mixed_monitor,
                &mut states,
            );

            let (master_gain, master_muted, limiter_enabled, vmic_enabled) =
                remote_peer_mixer.master.snapshot();

            if any_monitor
                && !master_muted
                && let Some(monitor) = monitor_sink.as_ref()
            {
                apply_master_bus_dsp(&mut mixed_monitor, 1.0, false, true);
                monitor.push_interleaved_stereo(&mixed_monitor);
            }
            if any_master
                && vmic_enabled
                && !master_muted
                && let Ok(guard) = master_sinks_slot.try_lock()
                && !guard.is_empty()
            {
                apply_master_bus_dsp(&mut mixed_master, master_gain, false, limiter_enabled);
                for (_, master_sink) in guard.iter() {
                    master_sink.push_interleaved_stereo(&mixed_master);
                }
            }
        }
        if now.saturating_duration_since(next_emit) > Duration::from_millis(60) {
            next_emit = now + frame_step;
        }
    }
}

/// Lock-free master bus DSP controls shared with the 5 ms multi-app mixer thread.
struct MasterMixControl {
    gain_bits: AtomicU32,
    muted: AtomicBool,
    limiter_enabled: AtomicBool,
    vmic_enabled: AtomicBool,
    local_enabled: AtomicBool,
    remote_enabled: AtomicBool,
}

impl MasterMixControl {
    fn from_ui(ui: &MediaUiState) -> Self {
        let ctrl = Self {
            gain_bits: AtomicU32::new(1.0f32.to_bits()),
            muted: AtomicBool::new(false),
            limiter_enabled: AtomicBool::new(true),
            vmic_enabled: AtomicBool::new(true),
            local_enabled: AtomicBool::new(true),
            remote_enabled: AtomicBool::new(true),
        };
        ctrl.sync(ui);
        ctrl
    }

    fn sync(&self, ui: &MediaUiState) {
        let gain = (f32::from(ui.master_bus.gain) / 100.0).clamp(0.0, 2.0);
        self.gain_bits.store(gain.to_bits(), Ordering::Relaxed);
        self.muted.store(ui.master_bus.muted, Ordering::Relaxed);
        self.limiter_enabled
            .store(ui.master_bus.limiter_enabled, Ordering::Relaxed);
        self.vmic_enabled.store(ui.vmic_enabled, Ordering::Relaxed);
        self.local_enabled
            .store(ui.master_bus.local_enabled, Ordering::Relaxed);
        self.remote_enabled
            .store(ui.master_bus.remote_enabled, Ordering::Relaxed);
    }

    fn snapshot(&self) -> (f32, bool, bool, bool, bool, bool) {
        (
            f32::from_bits(self.gain_bits.load(Ordering::Relaxed)),
            self.muted.load(Ordering::Relaxed),
            self.limiter_enabled.load(Ordering::Relaxed),
            self.vmic_enabled.load(Ordering::Relaxed),
            self.local_enabled.load(Ordering::Relaxed),
            self.remote_enabled.load(Ordering::Relaxed),
        )
    }
}

struct ActiveMultiAppMixer {
    stop_flag: Arc<AtomicBool>,
    captures: Vec<WasapiLoopbackCapture>,
    controls: HashMap<String, Arc<AppMixControl>>,
    master_control: Arc<MasterMixControl>,
    mixer_frames_out: Arc<AtomicU64>,
    worker: Option<JoinHandle<()>>,
}

impl ActiveMultiAppMixer {
    /// Starts the live multi-app mixer driven by a single 1.0x master clock (VoiceMeeter-style)
    /// so multiple apps + optional 440 Hz test tone always sum at exact 48 kHz without ever
    /// overflowing output sinks.
    #[allow(clippy::too_many_arguments)]
    fn start(
        targets: &[AudioCaptureTarget],
        ui: &MediaUiState,
        quic_tx_slots: QuicOutboundList,
        master_sinks_slot: MasterSinkList,
        monitor_sink: Option<Arc<WasapiAudioPlayback>>,
        remote_peer_mixer: Arc<RemotePeerMixer>,
        test_tone_enabled: Arc<AtomicBool>,
        ping_trigger: Arc<AtomicBool>,
        outbound_denoise_level: Arc<AtomicU8>,
    ) -> Result<Self, String> {
        let mut captures = Vec::with_capacity(targets.len());
        let mut channel_controls = Vec::with_capacity(targets.len());
        let mut controls = HashMap::with_capacity(targets.len());
        let (merged_tx, merged_rx) =
            mpsc::sync_channel::<(usize, Vec<f32>)>(MIXED_FRAME_QUEUE_CAPACITY * 2);
        let mut last_err = None;

        for target in targets {
            let source_id = match target {
                AudioCaptureTarget::Application { pid, .. } => format!("app-{pid}"),
                AudioCaptureTarget::SystemExcludingSelf => "system".into(),
            };
            let any_solo = ui.any_solo();
            let (init_gain, init_muted, init_mono, init_vmic, init_phone) = ui
                .track(&source_id)
                .map(|t| {
                    (
                        f32::from(t.gain) / 100.0,
                        t.muted || (any_solo && !t.solo),
                        t.channel_mode == ChannelMode::MonoSum,
                        t.route.feeds_virtual_mic(),
                        t.route.feeds_phone_output(),
                    )
                })
                .unwrap_or((1.0, false, false, true, true));
            let channel_id = channel_controls.len();
            match WasapiLoopbackCapture::start_for_target_tagged(
                target.clone(),
                channel_id,
                merged_tx.clone(),
            ) {
                Ok(cap) => {
                    let ctrl = Arc::new(AppMixControl::new(
                        init_gain, init_muted, init_mono, init_vmic, init_phone,
                    ));
                    captures.push(cap);
                    channel_controls.push(Arc::clone(&ctrl));
                    controls.insert(source_id, ctrl);
                }
                Err(err) => {
                    last_err = Some(err.to_string());
                }
            }
        }
        drop(merged_tx);

        if captures.is_empty() {
            return Err(last_err.unwrap_or_else(|| "无法启动所选应用的音频采集".into()));
        }

        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_for_worker = Arc::clone(&stop_flag);
        let master_control = Arc::new(MasterMixControl::from_ui(ui));
        let master_for_worker = Arc::clone(&master_control);
        let mixer_frames_out = Arc::new(AtomicU64::new(0));
        let frames_out_for_worker = Arc::clone(&mixer_frames_out);

        let worker = thread::Builder::new()
            .name("airrelay-app-mixer".into())
            .spawn(move || {
                run_multi_app_mixer(
                    merged_rx,
                    channel_controls,
                    master_for_worker,
                    quic_tx_slots,
                    master_sinks_slot,
                    monitor_sink,
                    remote_peer_mixer,
                    test_tone_enabled,
                    ping_trigger,
                    outbound_denoise_level,
                    frames_out_for_worker,
                    stop_for_worker,
                );
            })
            .map_err(|err| err.to_string())?;

        Ok(Self {
            stop_flag,
            captures,
            controls,
            master_control,
            mixer_frames_out,
            worker: Some(worker),
        })
    }

    fn debug_totals(&self) -> (u64, u64, u64, u64) {
        let mut cap_frames = 0u64;
        let mut cap_disc = 0u64;
        let mut cap_drop = 0u64;
        for cap in &self.captures {
            let s = cap.debug_stats();
            cap_frames += s.frames_sent;
            cap_disc += s.discontinuities;
            cap_drop += s.dropped_frames;
        }
        (
            cap_frames,
            cap_disc,
            cap_drop,
            self.mixer_frames_out.load(Ordering::Relaxed),
        )
    }

    fn sync_controls(&self, ui: &MediaUiState) {
        let any_solo = ui.any_solo();
        for (source_id, ctrl) in &self.controls {
            if let Some(track) = ui.track(source_id) {
                let eff_muted = track.muted || (any_solo && !track.solo);
                ctrl.set(
                    f32::from(track.gain) / 100.0,
                    eff_muted,
                    track.channel_mode == ChannelMode::MonoSum,
                    track.route.feeds_virtual_mic(),
                    track.route.feeds_phone_output(),
                );
            }
        }
        self.master_control.sync(ui);
    }

    fn level_for(&self, source_id: &str) -> Option<f32> {
        self.controls.get(source_id).map(|ctrl| ctrl.level())
    }

    fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        for cap in &mut self.captures {
            cap.stop();
        }
        self.captures.clear();
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for ActiveMultiAppMixer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[allow(clippy::too_many_arguments)]
fn run_multi_app_mixer(
    merged_rx: Receiver<(usize, Vec<f32>)>,
    channel_controls: Vec<Arc<AppMixControl>>,
    master_control: Arc<MasterMixControl>,
    quic_tx_slots: QuicOutboundList,
    master_sinks_slot: MasterSinkList,
    monitor_sink: Option<Arc<WasapiAudioPlayback>>,
    remote_peer_mixer: Arc<RemotePeerMixer>,
    test_tone_enabled: Arc<AtomicBool>,
    ping_trigger: Arc<AtomicBool>,
    outbound_denoise_level: Arc<AtomicU8>,
    mixer_frames_out: Arc<AtomicU64>,
    stop_flag: Arc<AtomicBool>,
) {
    let channel_count = channel_controls.len();
    let mut queues: Vec<VecDeque<Vec<f32>>> = (0..channel_count)
        .map(|_| VecDeque::with_capacity(MAX_CHANNEL_QUEUE_FRAMES + 2))
        .collect();
    let mut channel_primed = vec![false; channel_count];
    let mut channel_last_sample = vec![[0.0f32; 2]; channel_count];
    let mut remote_mix_states: HashMap<String, RemoteMixConsumerState> = HashMap::new();
    let mut outbound_denoiser = VoiceDenoiser::new(DEFAULT_SAMPLE_RATE_HZ, DEFAULT_CHANNELS);
    let ping_chirp = generate_acoustic_ping_chirp();
    let mut ping_cursor: Option<usize> = None;
    let mut burst_peaks = vec![0.0f32; channel_count];
    let mut received_flags = vec![false; channel_count];

    let frame_step = Duration::from_millis(u64::from(PCM_FRAME_DURATION_MS));
    let mut next_emit = Instant::now() + frame_step;
    let mut tone_phase = 0.0f32;
    let tone_step = TAU * 440.0 / 48_000.0;

    while !stop_flag.load(Ordering::Acquire) {
        burst_peaks.fill(0.0);
        received_flags.fill(false);

        // Wait until either a capture frame arrives OR the next 5.000 ms master clock tick.
        let wait_dur = next_emit.saturating_duration_since(Instant::now());
        match merged_rx.recv_timeout(wait_dur) {
            Ok((idx, frame)) => {
                if idx < channel_count {
                    let (l, r) = compute_stereo_levels(&frame, DEFAULT_CHANNELS);
                    burst_peaks[idx] = burst_peaks[idx].max(l.max(r));
                    received_flags[idx] = true;
                    if queues[idx].len() >= MAX_CHANNEL_QUEUE_FRAMES {
                        queues[idx].pop_front();
                    }
                    queues[idx].push_back(frame);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }

        // Drain any other frames that arrived in the same WASAPI packet burst.
        while let Ok((idx, frame)) = merged_rx.try_recv() {
            if idx < channel_count {
                let (l, r) = compute_stereo_levels(&frame, DEFAULT_CHANNELS);
                burst_peaks[idx] = burst_peaks[idx].max(l.max(r));
                received_flags[idx] = true;
                if queues[idx].len() >= MAX_CHANNEL_QUEUE_FRAMES {
                    queues[idx].pop_front();
                }
                queues[idx].push_back(frame);
            }
        }

        for (idx, ctrl) in channel_controls.iter().enumerate() {
            let prev = ctrl.level();
            let next_level = if received_flags[idx] {
                burst_peaks[idx].max(prev * METER_RELEASE_DECAY_PER_TICK)
            } else {
                prev * METER_RELEASE_DECAY_PER_TICK
            };
            ctrl.set_level(if next_level < METER_SILENCE_FLOOR {
                0.0
            } else {
                next_level.clamp(0.0, 1.0)
            });
        }

        // Emit at exact 1.0x master clock rate (200 frames/sec = 1 frame per 5 ms),
        // regardless of how many apps or test tones are active simultaneously.
        let now = Instant::now();
        let mut emitted_this_wake = 0usize;
        while now >= next_emit && emitted_this_wake < MAX_CHANNEL_QUEUE_FRAMES {
            next_emit += frame_step;
            emitted_this_wake += 1;

            let tone_on = test_tone_enabled.load(Ordering::Relaxed);
            let mut mixed_vmic = vec![0.0f32; FRAME_SAMPLES_INTERLEAVED];
            let mut mixed_phone = vec![0.0f32; FRAME_SAMPLES_INTERLEAVED];
            let mut any_vmic = false;
            let mut any_phone = false;

            for (idx, ctrl) in channel_controls.iter().enumerate() {
                if !channel_primed[idx] && queues[idx].len() >= 2 {
                    channel_primed[idx] = true;
                }
                if channel_primed[idx] {
                    if let Some(frame) = queues[idx].pop_front() {
                        if frame.len() >= 2 {
                            channel_last_sample[idx] =
                                [frame[frame.len() - 2], frame[frame.len() - 1]];
                        }
                        let gain = ctrl.effective_gain();
                        let (to_vmic, to_phone) = ctrl.routes();
                        if gain > 0.0 && (to_vmic || to_phone) {
                            let mono_sum = ctrl.is_mono_sum();
                            if to_vmic {
                                any_vmic = true;
                                accumulate_frame(&mut mixed_vmic, &frame, gain, mono_sum);
                            }
                            if to_phone {
                                any_phone = true;
                                accumulate_frame(&mut mixed_phone, &frame, gain, mono_sum);
                            }
                        }
                    } else {
                        // Brief WASAPI burst gap: smoothly decay the trailing sample instead of
                        // injecting a hard zero step click, then re-prime to 2 frames (10 ms).
                        channel_primed[idx] = false;
                        let last = &mut channel_last_sample[idx];
                        if last[0].abs() >= 1e-5 || last[1].abs() >= 1e-5 {
                            let gain = ctrl.effective_gain();
                            let (to_vmic, to_phone) = ctrl.routes();
                            if gain > 0.0 && (to_vmic || to_phone) {
                                let mono_sum = ctrl.is_mono_sum();
                                for i in 0..PCM_SAMPLES_PER_CHANNEL {
                                    last[0] *= 0.92;
                                    last[1] *= 0.92;
                                    let (sl, sr) = if mono_sum {
                                        let m = (last[0] + last[1]) * 0.5 * gain;
                                        (m, m)
                                    } else {
                                        (last[0] * gain, last[1] * gain)
                                    };
                                    if to_vmic {
                                        any_vmic = true;
                                        mixed_vmic[i * 2] += sl;
                                        mixed_vmic[i * 2 + 1] += sr;
                                    }
                                    if to_phone {
                                        any_phone = true;
                                        mixed_phone[i * 2] += sl;
                                        mixed_phone[i * 2 + 1] += sr;
                                    }
                                }
                            }
                            *last = [0.0, 0.0];
                        }
                    }
                }
            }

            // Sum one 5 ms frame from EVERY active remote peer's independent ring buffer.
            let mut mixed_remote_monitor = [0.0f32; FRAME_SAMPLES_INTERLEAVED];
            let (any_remote_master, any_remote_monitor) = remote_peer_mixer.mix_all_peers_into(
                &mut mixed_vmic,
                &mut mixed_remote_monitor,
                &mut remote_mix_states,
            );
            if any_remote_master {
                any_vmic = true;
            }
            if any_remote_monitor
                && !master_control.snapshot().1
                && let Some(monitor) = monitor_sink.as_ref()
            {
                apply_master_bus_dsp(&mut mixed_remote_monitor, 1.0, false, true);
                monitor.push_interleaved_stereo(&mixed_remote_monitor);
            }

            if tone_on {
                any_vmic = true;
                any_phone = true;
                for i in 0..PCM_SAMPLES_PER_CHANNEL {
                    let s = tone_phase.sin() * 0.22;
                    tone_phase = (tone_phase + tone_step) % TAU;
                    mixed_vmic[i * 2] += s;
                    mixed_vmic[i * 2 + 1] += s;
                    mixed_phone[i * 2] += s;
                    mixed_phone[i * 2 + 1] += s;
                }
            }

            // Inject the 20 ms acoustic calibration chirp ONLY into the outbound remote stream
            // (`mixed_phone`), never into local speakers, so the local mic only hears the echo.
            if ping_trigger.swap(false, Ordering::AcqRel) {
                ping_cursor = Some(0);
            }
            if let Some(cursor) = ping_cursor {
                any_phone = true;
                let remaining = ping_chirp.len().saturating_sub(cursor);
                let count = remaining.min(PCM_SAMPLES_PER_CHANNEL);
                for i in 0..count {
                    let s = ping_chirp[cursor + i];
                    mixed_phone[i * 2] += s;
                    mixed_phone[i * 2 + 1] += s;
                }
                let next_cursor = cursor + count;
                ping_cursor = if next_cursor >= ping_chirp.len() {
                    None
                } else {
                    Some(next_cursor)
                };
            }

            if any_vmic || any_phone {
                mixer_frames_out.fetch_add(1, Ordering::Relaxed);
                let (
                    master_gain,
                    master_muted,
                    limiter_enabled,
                    vmic_enabled,
                    local_enabled,
                    remote_enabled,
                ) = master_control.snapshot();

                if any_vmic && vmic_enabled && local_enabled && !master_muted {
                    apply_master_bus_dsp(&mut mixed_vmic, master_gain, false, limiter_enabled);
                    if let Ok(guard) = master_sinks_slot.try_lock() {
                        for (_, sink) in guard.iter() {
                            sink.push_interleaved_stereo(&mixed_vmic);
                        }
                    }
                }

                if any_phone && remote_enabled && !master_muted {
                    let outbound_mode =
                        DenoiseMode::from_u8(outbound_denoise_level.load(Ordering::Relaxed));
                    outbound_denoiser.set_mode(outbound_mode);
                    outbound_denoiser.process_interleaved(&mut mixed_phone);
                    apply_master_bus_dsp(&mut mixed_phone, master_gain, false, limiter_enabled);
                    if let Ok(guard) = quic_tx_slots.try_lock() {
                        for (_, _, tx) in guard.iter() {
                            let _ = tx.try_send(mixed_phone.clone());
                        }
                    }
                }
            }
        }
        // Prevent runaway catch-up if the thread was suspended by OS sleep/hibernation.
        if now.saturating_duration_since(next_emit) > Duration::from_millis(60) {
            next_emit = now + frame_step;
        }
    }
}

fn accumulate_frame(dst: &mut [f32], src: &[f32], gain: f32, mono_sum: bool) {
    if mono_sum {
        for (d, s) in dst.chunks_exact_mut(2).zip(src.chunks_exact(2)) {
            let mono = (s[0] + s[1]) * 0.5 * gain;
            d[0] += mono;
            d[1] += mono;
        }
    } else {
        for (d, &s) in dst.iter_mut().zip(src.iter()) {
            *d += s * gain;
        }
    }
}

/// Application-layer controller for multi-app live mixing, virtual output device routing,
/// and QUIC Datagram audio streaming on Windows.
pub struct AudioBridge {
    local_device_id: String,
    playback: Option<Arc<WasapiAudioPlayback>>,
    remote_peer_mixer: Arc<RemotePeerMixer>,
    remote_mixer_stop: Arc<AtomicBool>,
    remote_mixer_worker: Option<JoinHandle<()>>,
    transport: Option<QuinnAudioTransport>,
    active_mixer: Option<ActiveMultiAppMixer>,
    quic_tx_slots: QuicOutboundList,
    master_sinks_slot: MasterSinkList,
    mixer_active: Arc<AtomicBool>,
    test_tone_enabled: Arc<AtomicBool>,
    ping_trigger: Arc<AtomicBool>,
    outbound_denoise_level: Arc<AtomicU8>,
    ping_result_slot: Arc<Mutex<Option<LatencyPingStatus>>>,
    standalone_tone_stop: Option<Arc<AtomicBool>>,
    selected_apps: Vec<AudioCaptureTarget>,
    sending_targets: HashMap<String, SocketAddr>,
    pending_remote_send_target: Option<(String, SocketAddr)>,
    native_icons: HashMap<u32, Arc<Image>>,
    pending_telemetry: Vec<AudioTelemetryUpdate>,
    pending_control: Vec<RemoteControlInbound>,
    last_telemetry_at: Option<Instant>,
    incoming_peer_last_seen: HashMap<String, Instant>,
    auto_added_incoming_peers: HashSet<String>,
    /// Tracks outbound static-IP unicast probe timestamps keyed by peer IP for RTT measurement.
    probe_sent_at: HashMap<std::net::IpAddr, Instant>,
}

impl AudioBridge {
    /// Starts the local QUIC/LAN audio endpoint (bound to UDP `service_port`) and Windows playback
    /// sink (muted by default until the user enables track monitoring `监`).
    pub fn start(
        service_port: u16,
        local_device_id: DeviceId,
        allowed_peers: Vec<DeviceId>,
    ) -> Self {
        let playback = WasapiAudioPlayback::start().ok().map(|sink| {
            sink.set_muted(true);
            Arc::new(sink)
        });
        let master_sinks_slot: MasterSinkList = Arc::new(Mutex::new(Vec::new()));
        let remote_peer_mixer = Arc::new(RemotePeerMixer::new());
        let mixer_active = Arc::new(AtomicBool::new(false));
        let remote_mixer_stop = Arc::new(AtomicBool::new(false));
        let remote_mixer_worker = {
            let mixer_for_thread = Arc::clone(&remote_peer_mixer);
            let monitor_for_thread = playback.clone();
            let master_for_thread = Arc::clone(&master_sinks_slot);
            let active_for_thread = Arc::clone(&mixer_active);
            let stop_for_thread = Arc::clone(&remote_mixer_stop);
            thread::Builder::new()
                .name("airrelay-remote-mixer".into())
                .spawn(move || {
                    run_standalone_remote_mixer(
                        mixer_for_thread,
                        monitor_for_thread,
                        master_for_thread,
                        active_for_thread,
                        stop_for_thread,
                    );
                })
                .ok()
        };
        let composite_sink: Arc<dyn AudioPlaybackSink> = Arc::new(CompositeRemoteSink {
            monitor_sink: playback.clone(),
            remote_peer_mixer: Arc::clone(&remote_peer_mixer),
        });
        let local_id_string = local_device_id.as_str().to_string();
        let transport = QuinnAudioTransport::start(
            service_port,
            local_device_id,
            allowed_peers,
            Some(composite_sink),
        )
        .ok();

        Self {
            local_device_id: local_id_string,
            playback,
            remote_peer_mixer,
            remote_mixer_stop,
            remote_mixer_worker,
            transport,
            active_mixer: None,
            quic_tx_slots: Arc::new(Mutex::new(Vec::new())),
            master_sinks_slot,
            mixer_active,
            test_tone_enabled: Arc::new(AtomicBool::new(false)),
            ping_trigger: Arc::new(AtomicBool::new(false)),
            outbound_denoise_level: Arc::new(AtomicU8::new(0)),
            ping_result_slot: Arc::new(Mutex::new(None)),
            standalone_tone_stop: None,
            selected_apps: Vec::new(),
            sending_targets: HashMap::new(),
            pending_remote_send_target: None,
            native_icons: HashMap::new(),
            pending_telemetry: Vec::with_capacity(16),
            pending_control: Vec::with_capacity(8),
            last_telemetry_at: None,
            incoming_peer_last_seen: HashMap::new(),
            auto_added_incoming_peers: HashSet::new(),
            probe_sent_at: HashMap::new(),
        }
    }

    /// Toggles optional QUIC TLS 1.3 encryption for outbound LAN audio streams.
    pub fn set_encrypted_transport(&self, enabled: bool) {
        if let Some(transport) = self.transport.as_ref() {
            transport.set_encrypted_transport(enabled);
        }
    }

    /// Synchronizes the QUIC paired-peer allowlist (`NFR-04`) and stops any outbound stream
    /// targeting a device that is no longer paired.
    pub fn sync_allowed_peers(&mut self, paired_ids: &[String], ui: &mut MediaUiState) {
        if let Some(transport) = self.transport.as_ref() {
            transport.set_allowed_peers(paired_ids.iter().cloned());
        }
        let stale: Vec<String> = self
            .sending_targets
            .keys()
            .filter(|id| !paired_ids.iter().any(|p| p == *id))
            .cloned()
            .collect();
        for id in stale {
            self.stop_sending_to(&id, ui);
        }
    }

    /// Updates available Windows render output devices scanned on a background thread
    /// and opens any persisted output selections that are currently connected.
    pub fn apply_refreshed_output_devices(
        &mut self,
        devices: Vec<AudioOutputDeviceEntry>,
        ui: &mut MediaUiState,
    ) {
        ui.output_devices = devices;
        let desired = ui.master_output_device_ids.clone();
        for id in desired {
            let is_present = ui.output_devices.iter().any(|d| d.id == id);
            let already_open = self
                .master_sinks_slot
                .lock()
                .map(|list| list.iter().any(|(open_id, _)| open_id == &id))
                .unwrap_or(false);
            if is_present && !already_open {
                self.open_master_output_sink(id, ui);
            }
        }
    }

    /// Toggles a Windows audio output device on/off in the multi-output Master Bus.
    pub fn toggle_master_output_device(&mut self, device_id: String, ui: &mut MediaUiState) {
        let removed_sink = self.master_sinks_slot.lock().ok().and_then(|mut list| {
            list.iter()
                .position(|(id, _)| id == &device_id)
                .map(|idx| list.remove(idx).1)
        });
        if let Some(sink) = removed_sink {
            sink.stop();
            ui.master_output_device_ids.retain(|id| id != &device_id);
            ui.audio_error = None;
            return;
        }
        self.open_master_output_sink(device_id, ui);
    }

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

    fn spawn_standalone_test_tone(&mut self) {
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

    /// Stops and clears active local Master Bus output sinks belonging to a specific category
    /// (`virtual_only = true` clears virtual microphones; `false` clears physical speakers/headphones).
    pub fn clear_master_output_devices_by_virtual(
        &mut self,
        virtual_only: bool,
        ui: &mut MediaUiState,
    ) {
        let target_ids: Vec<String> = ui
            .output_devices
            .iter()
            .filter(|d| d.is_virtual == virtual_only)
            .map(|d| d.id.clone())
            .collect();
        if let Ok(mut list) = self.master_sinks_slot.lock() {
            let mut idx = 0;
            while idx < list.len() {
                if target_ids.contains(&list[idx].0) {
                    let (_, sink) = list.remove(idx);
                    sink.stop();
                } else {
                    idx += 1;
                }
            }
        }
        ui.master_output_device_ids
            .retain(|id| !target_ids.contains(id));
        ui.audio_error = None;
    }

    fn open_master_output_sink(&mut self, device_id: String, ui: &mut MediaUiState) {
        match WasapiAudioPlayback::start_on_device(Some(&device_id)) {
            Ok(sink) => {
                if let Ok(mut list) = self.master_sinks_slot.lock() {
                    list.push((device_id.clone(), Arc::new(sink)));
                }
                if !ui.master_output_device_ids.contains(&device_id) {
                    ui.master_output_device_ids.push(device_id);
                }
                ui.audio_error = None;
            }
            Err(err) => {
                ui.master_output_device_ids.retain(|id| id != &device_id);
                ui.audio_error = Some(format!("无法打开输出音频设备：{err}"));
            }
        }
    }

    /// Rebuilds the live multi-app WASAPI capture + mixer pipeline whenever `selected_apps` changes.
    fn rebuild_live_mixer(&mut self, ui: &mut MediaUiState) {
        if let Some(mut prev) = self.active_mixer.take() {
            prev.stop();
        }
        self.mixer_active.store(false, Ordering::Release);
        if self.selected_apps.is_empty() {
            if !self.sending_targets.is_empty() {
                self.stop_sending(ui);
            }
            if self.test_tone_enabled.load(Ordering::Acquire) {
                self.spawn_standalone_test_tone();
            }
            return;
        }
        // Stop standalone test tone thread because the live mixer now sums it on the single 1.0x clock.
        if let Some(stop) = self.standalone_tone_stop.take() {
            stop.store(true, Ordering::Release);
        }
        self.remote_peer_mixer.drain_reset_all();
        match ActiveMultiAppMixer::start(
            &self.selected_apps,
            ui,
            Arc::clone(&self.quic_tx_slots),
            Arc::clone(&self.master_sinks_slot),
            self.playback.clone(),
            Arc::clone(&self.remote_peer_mixer),
            Arc::clone(&self.test_tone_enabled),
            Arc::clone(&self.ping_trigger),
            Arc::clone(&self.outbound_denoise_level),
        ) {
            Ok(mixer) => {
                self.active_mixer = Some(mixer);
                self.mixer_active.store(true, Ordering::Release);
                ui.audio_error = None;
            }
            Err(err) => {
                ui.audio_error = Some(err);
            }
        }
    }

    pub fn is_sending_to(&self, device_id: &str) -> bool {
        self.sending_targets.contains_key(device_id)
    }

    /// Applies a background-scanned application list and caches decoded native PNG icons
    /// for O(1) rendering without ever blocking the UI thread.
    pub fn apply_refreshed_applications(
        &mut self,
        apps: Vec<AudioProcessEntry>,
        ui: &mut MediaUiState,
    ) {
        let mut next_icons = HashMap::with_capacity(apps.len());
        for app in &apps {
            if let Some(existing) = self.native_icons.get(&app.pid) {
                next_icons.insert(app.pid, Arc::clone(existing));
            } else if let Some(png_bytes) = app.icon_png.clone() {
                next_icons.insert(
                    app.pid,
                    Arc::new(Image::from_bytes(ImageFormat::Png, png_bytes)),
                );
            }
        }
        for target in &self.selected_apps {
            if let AudioCaptureTarget::Application { pid, .. } = target
                && !next_icons.contains_key(pid)
                && let Some(existing) = self.native_icons.get(pid)
            {
                next_icons.insert(*pid, Arc::clone(existing));
            }
        }
        self.native_icons = next_icons;
        ui.capturable_apps = apps;
    }

    pub fn native_icon_for_pid(&self, pid: u32) -> Option<Arc<Image>> {
        self.native_icons.get(&pid).cloned()
    }

    /// Toggles an application audio source: clicking once adds it to capture + mixer,
    /// clicking again cancels capture and removes its mixer track.
    pub fn toggle_capture_app(&mut self, pid: u32, app_name: String, ui: &mut MediaUiState) {
        let source_id = format!("app-{pid}");
        if let Some(pos) = self.selected_apps.iter().position(
            |target| matches!(target, AudioCaptureTarget::Application { pid: p, .. } if *p == pid),
        ) {
            self.selected_apps.remove(pos);
            ui.remove_audio_source(&source_id);
        } else {
            self.selected_apps.push(AudioCaptureTarget::Application {
                pid,
                app_name: app_name.clone(),
            });
            if !ui.audio_sources.iter().any(|s| s.source_id == source_id) {
                ui.audio_sources.push(AudioSourceEntry {
                    source_id: source_id.clone(),
                    device_name: app_name,
                    source_label: "应用音源".into(),
                    kind: AudioSourceKind::DesktopLoopback,
                    base_level_l: 0.0,
                    base_level_r: 0.0,
                });
            }
            ui.add_audio_source_by_id(&source_id);
            ui.active_mixer_tab = MixerTab::Apps;
        }

        ui.selected_capture_apps = self.selected_apps.clone();
        ui.audio_error = None;
        self.rebuild_live_mixer(ui);
    }

    /// Removes a software/music capture track by its `app-{pid}` source ID, keeping the
    /// left sidebar chips, WASAPI capture handles, and mixer in sync.
    pub fn remove_capture_app_by_source_id(&mut self, source_id: &str, ui: &mut MediaUiState) {
        if let Some(pid_str) = source_id.strip_prefix("app-")
            && let Ok(pid) = pid_str.parse::<u32>()
            && let Some(pos) = self.selected_apps.iter().position(|target| {
                matches!(target, AudioCaptureTarget::Application { pid: p, .. } if *p == pid)
            })
        {
            self.selected_apps.remove(pos);
            ui.selected_capture_apps = self.selected_apps.clone();
            ui.remove_audio_source(source_id);
            self.rebuild_live_mixer(ui);
            return;
        }
        ui.remove_audio_track(source_id);
    }

    /// Starts outbound QUIC Datagram streaming to `device_id` concurrently alongside any other
    /// active outbound targets (multi-device fan-out fed by the single 1.0x live multi-app mixer).
    pub fn start_sending_to(
        &mut self,
        device_id: &str,
        target_addr: SocketAddr,
        ui: &mut MediaUiState,
    ) {
        if self.sending_targets.contains_key(device_id) {
            self.stop_sending_to(device_id, ui);
        }

        if !ui.paired_device_ids.iter().any(|id| id == device_id) {
            ui.audio_connection_status = AudioConnectionStatus::RejectedUnpaired;
            ui.audio_error = Some("未配对设备已拦截：仅允许向已配对设备推送音频".into());
            return;
        }

        if self.selected_apps.is_empty() {
            ui.audio_error = Some("请先点击「添加音源」选择要采集的应用".into());
            ui.show_capture_source_popover = true;
            return;
        }

        if self.transport.is_none() {
            ui.audio_error = Some("QUIC 音频传输端口未就绪".into());
            return;
        }

        if self.active_mixer.is_none() {
            self.rebuild_live_mixer(ui);
            if self.active_mixer.is_none() {
                return;
            }
        }

        let (tx, rx) = mpsc::sync_channel::<Vec<f32>>(MIXED_FRAME_QUEUE_CAPACITY);
        if let Ok(mut guard) = self.quic_tx_slots.lock() {
            guard.retain(|(id, _, _)| id != device_id);
            guard.push((device_id.to_string(), target_addr, tx));
        }

        if let Some(transport) = self.transport.as_ref()
            && let Err(err) = transport.start_sending_to(target_addr, rx)
        {
            if let Ok(mut guard) = self.quic_tx_slots.lock() {
                guard.retain(|(id, _, _)| id != device_id);
            }
            ui.audio_error = Some(err.to_string());
            return;
        }

        self.sending_targets
            .insert(device_id.to_string(), target_addr);
        if !ui
            .audio_streaming_target_ids
            .iter()
            .any(|id| id == device_id)
        {
            ui.audio_streaming_target_ids.push(device_id.to_string());
        }
        ui.audio_error = None;
    }

    /// Stops outbound streaming to a single paired device without interrupting other active targets.
    pub fn stop_sending_to(&mut self, device_id: &str, ui: &mut MediaUiState) {
        if let Ok(mut guard) = self.quic_tx_slots.lock() {
            guard.retain(|(id, _, _)| id != device_id);
        }
        if let Some(addr) = self.sending_targets.remove(device_id)
            && let Some(transport) = self.transport.as_ref()
        {
            transport.stop_sending_to(addr);
        }
        ui.audio_streaming_target_ids.retain(|id| id != device_id);
        if self.sending_targets.is_empty() && ui.incoming_audio_peers.is_empty() {
            ui.audio_connection_status = AudioConnectionStatus::Idle;
        }
    }

    /// Stops all outbound QUIC sending while keeping the local live multi-app mixer active.
    pub fn stop_sending(&mut self, ui: &mut MediaUiState) {
        if let Ok(mut guard) = self.quic_tx_slots.lock() {
            guard.clear();
        }
        if let Some(transport) = self.transport.as_ref() {
            transport.stop_sending();
        }
        self.sending_targets.clear();
        ui.audio_streaming_target_ids.clear();
        if ui.incoming_audio_peers.is_empty() {
            ui.audio_connection_status = AudioConnectionStatus::Idle;
        }
    }

    /// Applies UI master/monitoring, solo, mono-sum, streaming bitrate, and per-app gain/mute controls atomically.
    pub fn sync_playback_controls(&self, ui: &MediaUiState) {
        if let Some(transport) = self.transport.as_ref() {
            transport.set_target_bitrate_bps(u32::from(ui.master_bus.stream_bitrate_kbps) * 1_000);
            transport.set_encrypted_transport(ui.encrypted_transport);
        }
        if let Some(mixer) = self.active_mixer.as_ref() {
            mixer.sync_controls(ui);
        }
        self.remote_peer_mixer.sync_from_ui(ui);
        let Some(playback) = self.playback.as_ref() else {
            return;
        };
        let any_solo = ui.any_solo();
        let any_monitoring = ui
            .mixer_tracks
            .iter()
            .any(|t| t.monitoring && !t.muted && (!any_solo || t.solo));
        let should_mute = !any_monitoring || ui.master_bus.muted;
        let master_gain = f32::from(ui.master_bus.gain) / 100.0;
        let buffer_ms = ui.master_bus.output_buffer_ms;
        if let Ok(list) = self.master_sinks_slot.try_lock() {
            for (_, sink) in list.iter() {
                sink.set_prebuffer_ms(buffer_ms);
            }
        }
        playback.set_prebuffer_ms(buffer_ms);
        playback.set_muted(should_mute);
        playback.set_gain(master_gain);
    }

    pub fn local_device_id(&self) -> &str {
        &self.local_device_id
    }

    pub fn local_listen_port(&self) -> u16 {
        self.transport
            .as_ref()
            .map(|t| t.local_addr().port())
            .unwrap_or(0)
    }

    /// Queries a paired remote peer's authoritative audio state over QUIC.
    pub fn query_remote_peer_state(&self, target_addr: SocketAddr) {
        let port = self.local_listen_port();
        if port == 0 {
            return;
        }
        if let Some(transport) = self.transport.as_ref() {
            let _ = transport.send_control(
                target_addr,
                RemoteControlPacket::QueryState {
                    requester_listen_port: port,
                },
            );
        }
    }

    /// Sends a non-blocking unicast `QueryState` probe to a persisted static-IP peer and records
    /// the send timestamp so the reply updates liveness and measured RTT even without mDNS.
    pub fn probe_static_peer(&mut self, target_addr: SocketAddr) {
        let port = self.local_listen_port();
        if port == 0 {
            return;
        }
        self.probe_sent_at.insert(target_addr.ip(), Instant::now());
        if let Some(transport) = self.transport.as_ref() {
            let _ = transport.send_control(
                target_addr,
                RemoteControlPacket::QueryState {
                    requester_listen_port: port,
                },
            );
        }
    }

    /// Pushes NDI-inspired tally state (`on_program` / `on_preview`) to a paired source peer.
    pub fn send_tally(&self, target_addr: SocketAddr, tally: TallyState) {
        if let Some(transport) = self.transport.as_ref() {
            let _ = transport.send_control(target_addr, RemoteControlPacket::SetTally { tally });
        }
    }

    /// Sends a unified `MetadataFrame` over the authenticated QUIC control channel.
    #[allow(
        dead_code,
        reason = "desktop outbound metadata sender for PC-to-PC telemetry"
    )]
    pub fn send_metadata(&self, target_addr: SocketAddr, frame: MetadataFrame) {
        if let Some(transport) = self.transport.as_ref() {
            let _ = transport.send_control(target_addr, RemoteControlPacket::Metadata(frame));
        }
    }

    /// Sends NDI Zero-Idle video subscription status (`true` = resume encoding, `false` = pause).
    pub fn send_video_subscription(&self, target_addr: SocketAddr, active: bool) {
        if let Some(transport) = self.transport.as_ref() {
            let _ = transport.send_control(
                target_addr,
                RemoteControlPacket::SetVideoSubscription { active },
            );
        }
    }

    /// Requests an immediate H.264 IDR keyframe (PLI) from the video sender over QUIC control.
    pub fn request_video_keyframe(&self, target_addr: SocketAddr) {
        if let Some(transport) = self.transport.as_ref() {
            let _ = transport.send_control(target_addr, RemoteControlPacket::RequestKeyframe);
        }
    }

    /// Switches a paired remote peer's role (`Standby` / `InputSource` / `OutputSpeaker` / `Duplex`)
    /// from this device, updating both local send/receive routing and notifying the peer over QUIC.
    pub fn apply_remote_peer_role(
        &mut self,
        peer_device_id: &str,
        target_addr: SocketAddr,
        role: PeerAudioRole,
        ui: &mut MediaUiState,
    ) {
        let port = self.local_listen_port();
        if !ui.paired_device_ids.iter().any(|id| id == peer_device_id) {
            ui.remote_control_notice = Some("仅允许控制已配对设备".into());
            return;
        }

        ui.desired_remote_roles
            .insert(peer_device_id.to_string(), role);

        // Local side: if we want the peer to act as an output speaker, start streaming to it
        // (alongside any other active targets); otherwise stop sending to this peer only.
        if role.wants_peer_play() {
            if !self.is_sending_to(peer_device_id) {
                self.start_sending_to(peer_device_id, target_addr, ui);
            }
        } else if self.is_sending_to(peer_device_id) {
            self.stop_sending_to(peer_device_id, ui);
        }

        // Local side: if we want the peer to act as an input source, ensure its mixer track
        // exists locally and routes to the local Master Bus so the user immediately hears/mixes it.
        // When leaving InputSource/Duplex, remove the remote input track from the local mixer.
        let source_id = format!("{peer_device_id}-mic");
        if role.wants_peer_send() {
            ui.add_audio_source_by_id(&source_id);
            if let Some(track) = ui
                .mixer_tracks
                .iter_mut()
                .find(|t| t.source_id == source_id)
            {
                track.muted = false;
                track.route.virtual_mic = true;
            }
        } else {
            ui.remove_audio_track(&source_id);
        }

        if port != 0
            && let Some(transport) = self.transport.as_ref()
        {
            let _ = transport.send_control(
                target_addr,
                RemoteControlPacket::ApplyRole {
                    requester_listen_port: port,
                    want_peer_send: role.wants_peer_send(),
                    want_peer_play: role.wants_peer_play(),
                },
            );
        }
        ui.remote_control_notice = Some(format!("已下发模式切换：{}", role.label()));
    }

    /// Requests a remote peer to switch its active playback endpoint (temporary speaker / virtual mic).
    pub fn set_remote_output_device(&self, target_addr: SocketAddr, device_id: Option<String>) {
        let port = self.local_listen_port();
        if port == 0 {
            return;
        }
        if let Some(transport) = self.transport.as_ref() {
            let _ = transport.send_control(
                target_addr,
                RemoteControlPacket::SetOutputDevice {
                    requester_listen_port: port,
                    device_id,
                },
            );
        }
    }

    /// Requests a remote peer to mute or unmute its local playback output.
    pub fn set_remote_playback_muted(&self, target_addr: SocketAddr, muted: bool) {
        let port = self.local_listen_port();
        if port == 0 {
            return;
        }
        if let Some(transport) = self.transport.as_ref() {
            let _ = transport.send_control(
                target_addr,
                RemoteControlPacket::SetPlaybackMuted {
                    requester_listen_port: port,
                    muted,
                },
            );
        }
    }

    /// Requests a remote peer to toggle capturing a whitelisted application.
    pub fn toggle_remote_capture_app(&self, target_addr: SocketAddr, process_name: String) {
        let port = self.local_listen_port();
        if port == 0 {
            return;
        }
        if let Some(transport) = self.transport.as_ref() {
            let _ = transport.send_control(
                target_addr,
                RemoteControlPacket::ToggleCaptureApp {
                    requester_listen_port: port,
                    process_name,
                },
            );
        }
    }

    /// Requests a remote peer (e.g. iPhone/iPad) to enable or disable its microphone capture
    /// and stream into this PC's mixer.
    pub fn set_remote_mic_enabled(
        &mut self,
        peer_device_id: &str,
        target_addr: SocketAddr,
        enabled: bool,
        ui: &mut MediaUiState,
    ) {
        let port = self.local_listen_port();
        if port == 0 {
            return;
        }
        let source_id = format!("{peer_device_id}-mic");
        if enabled {
            ui.add_audio_source_by_id(&source_id);
            if let Some(track) = ui
                .mixer_tracks
                .iter_mut()
                .find(|t| t.source_id == source_id)
            {
                track.muted = false;
                track.route.virtual_mic = true;
            }
        }
        if let Some(snap) = ui.remote_peer_states.get_mut(peer_device_id) {
            snap.mic_enabled = enabled;
            if enabled {
                snap.sending_to_device_id = Some(self.local_device_id.clone());
            } else if snap.sending_to_device_id.as_deref() == Some(self.local_device_id.as_str()) {
                snap.sending_to_device_id = None;
            }
        }
        if let Some(transport) = self.transport.as_ref() {
            let _ = transport.send_control(
                target_addr,
                RemoteControlPacket::SetMicEnabled {
                    requester_listen_port: port,
                    enabled,
                },
            );
        }
    }

    /// Requests a remote peer to switch its active microphone / audio input endpoint.
    pub fn set_remote_input_device(&self, target_addr: SocketAddr, device_id: Option<String>) {
        let port = self.local_listen_port();
        if port == 0 {
            return;
        }
        if let Some(transport) = self.transport.as_ref() {
            let _ = transport.send_control(
                target_addr,
                RemoteControlPacket::SetInputDevice {
                    requester_listen_port: port,
                    device_id,
                },
            );
        }
    }

    /// Pushes camera ISP & hardware H.264 encoder settings to a paired mobile peer.
    pub fn set_remote_video_config(
        &self,
        target_addr: SocketAddr,
        config: relay_protocol::control::RemoteVideoConfig,
    ) {
        let port = self.local_listen_port();
        if port == 0 {
            return;
        }
        if let Some(transport) = self.transport.as_ref() {
            let _ = transport.send_control(
                target_addr,
                RemoteControlPacket::SetVideoConfig {
                    requester_listen_port: port,
                    config,
                },
            );
        }
    }

    /// Requests a remote peer to change its outbound audio streaming quality (`0` = lossless PCM).
    pub fn set_remote_stream_bitrate(&self, target_addr: SocketAddr, bitrate_kbps: u16) {
        let port = self.local_listen_port();
        if port == 0 {
            return;
        }
        if let Some(transport) = self.transport.as_ref() {
            let _ = transport.send_control(
                target_addr,
                RemoteControlPacket::SetStreamBitrate {
                    requester_listen_port: port,
                    bitrate_kbps,
                },
            );
        }
    }

    /// Requests a remote sender peer to set its outbound voice denoise level (`0` = Off, `1` = Standard, `2` = Strong).
    pub fn set_remote_denoise_level(&self, target_addr: SocketAddr, level: u8) {
        let port = self.local_listen_port();
        if port == 0 {
            return;
        }
        if let Some(transport) = self.transport.as_ref() {
            let _ = transport.send_control(
                target_addr,
                RemoteControlPacket::SetDenoiseLevel {
                    requester_listen_port: port,
                    level: DenoiseMode::from_u8(level).as_u8(),
                },
            );
        }
    }

    /// Builds an authoritative snapshot of this device's audio state for paired controllers.
    pub fn build_local_state_snapshot(&self, ui: &MediaUiState) -> PeerAudioStateSnapshot {
        let output_devices = ui
            .output_devices
            .iter()
            .map(|d| RemoteOutputDevice {
                id: d.id.clone(),
                name: d.name.clone(),
                is_virtual: d.is_virtual,
                is_default: d.is_default,
            })
            .collect();
        let capturable_apps = ui
            .capturable_apps
            .iter()
            .map(|app| {
                let active = self.selected_apps.iter().any(|target| {
                    matches!(target, AudioCaptureTarget::Application { pid, .. } if *pid == app.pid)
                });
                RemoteAppSource {
                    process_name: app.exe_name.clone(),
                    display_name: app.app_name.clone(),
                    category: app.category.label().to_string(),
                    active,
                }
            })
            .collect();

        let sending_ids: Vec<String> = self.sending_targets.keys().cloned().collect();
        PeerAudioStateSnapshot {
            device_id: self.local_device_id.clone(),
            sending_to_device_id: sending_ids.first().cloned().or_else(|| {
                self.pending_remote_send_target
                    .as_ref()
                    .map(|(id, _)| id.clone())
            }),
            playback_enabled: ui.vmic_enabled && !ui.master_output_device_ids.is_empty(),
            playback_muted: ui.master_bus.muted,
            selected_output_device_ids: ui.master_output_device_ids.clone(),
            output_devices,
            capturable_apps,
            allow_remote_control: ui.allow_remote_control,
            stream_bitrate_kbps: ui.master_bus.stream_bitrate_kbps,
            mic_enabled: false,
            selected_input_device_id: None,
            input_devices: Vec::new(),
            sending_to_device_ids: sending_ids,
            denoise_level: self.outbound_denoise_level.load(Ordering::Relaxed),
        }
    }

    fn set_single_output_device(&mut self, device_id: Option<String>, ui: &mut MediaUiState) {
        if let Ok(mut list) = self.master_sinks_slot.lock() {
            for (_, sink) in list.drain(..) {
                sink.stop();
            }
        }
        ui.master_output_device_ids.clear();
        if let Some(id) = device_id {
            ui.vmic_enabled = true;
            self.open_master_output_sink(id, ui);
        }
    }

    fn ensure_default_playback_output_open(&mut self, ui: &mut MediaUiState) {
        ui.vmic_enabled = true;
        if !ui.master_output_device_ids.is_empty() {
            return;
        }
        let preferred = ui
            .output_devices
            .iter()
            .find(|d| d.is_default && !d.is_virtual)
            .or_else(|| ui.output_devices.iter().find(|d| !d.is_virtual))
            .or_else(|| ui.output_devices.first())
            .map(|d| d.id.clone());
        if let Some(id) = preferred {
            self.open_master_output_sink(id, ui);
        }
    }

    fn poll_and_handle_remote_control(&mut self, ui: &mut MediaUiState) -> bool {
        self.pending_control.clear();
        if let Some(transport) = self.transport.as_ref() {
            transport.poll_control_events(&mut self.pending_control);
        }
        if self.pending_control.is_empty() {
            return false;
        }

        let now = Instant::now();
        let events: Vec<RemoteControlInbound> = self.pending_control.drain(..).collect();
        for inbound in events {
            ui.peer_last_pong
                .insert(inbound.peer_device_id.clone(), now);
            match inbound.packet {
                RemoteControlPacket::StateSnapshot(snapshot) => {
                    if let Some(sent_at) = self.probe_sent_at.remove(&inbound.peer_addr.ip()) {
                        let rtt_ms = sent_at.elapsed().as_millis().min(9999) as u32;
                        ui.peer_probe_rtt_ms
                            .insert(inbound.peer_device_id.clone(), rtt_ms);
                    }
                    if !snapshot.allow_remote_control {
                        ui.desired_remote_roles.remove(&inbound.peer_device_id);
                    }
                    // When controller-side forced denoise is OFF, mirror the remote sender's
                    // authoritative denoise level onto its matching mixer track.
                    if !ui.force_controller_denoise {
                        let source_id = format!("dev-{}", inbound.peer_device_id);
                        if let Some(track) = ui.track_mut(&source_id) {
                            track.denoise =
                                crate::view_model::DenoiseLevel::from_u8(snapshot.denoise_level);
                        }
                    }
                    ui.remote_peer_states
                        .insert(inbound.peer_device_id.clone(), snapshot);
                    ui.remote_control_notice = None;
                }
                RemoteControlPacket::QueryState {
                    requester_listen_port,
                } => {
                    let reply_addr = SocketAddr::new(inbound.peer_addr.ip(), requester_listen_port);
                    let snap = self.build_local_state_snapshot(ui);
                    if let Some(transport) = self.transport.as_ref() {
                        let _ = transport
                            .send_control(reply_addr, RemoteControlPacket::StateSnapshot(snap));
                    }
                }
                RemoteControlPacket::ApplyRole {
                    requester_listen_port,
                    want_peer_send,
                    want_peer_play,
                } => {
                    let reply_addr = SocketAddr::new(inbound.peer_addr.ip(), requester_listen_port);
                    if ui.allow_remote_control {
                        if want_peer_play {
                            let source_id = format!("{}-mic", inbound.peer_device_id);
                            ui.add_audio_source_by_id(&source_id);
                            if let Some(track) = ui
                                .mixer_tracks
                                .iter_mut()
                                .find(|t| t.source_id == source_id)
                            {
                                track.muted = false;
                                track.route.virtual_mic = true;
                            }
                            ui.master_bus.muted = false;
                            self.ensure_default_playback_output_open(ui);
                        } else {
                            let source_id = format!("{}-mic", inbound.peer_device_id);
                            if let Some(track) = ui
                                .mixer_tracks
                                .iter_mut()
                                .find(|t| t.source_id == source_id)
                            {
                                track.muted = true;
                            }
                        }

                        if want_peer_send {
                            self.pending_remote_send_target =
                                Some((inbound.peer_device_id.clone(), reply_addr));
                            if !self.selected_apps.is_empty() {
                                self.start_sending_to(&inbound.peer_device_id, reply_addr, ui);
                            }
                        } else {
                            if self
                                .pending_remote_send_target
                                .as_ref()
                                .is_some_and(|(id, _)| id == &inbound.peer_device_id)
                            {
                                self.pending_remote_send_target = None;
                            }
                            if self.is_sending_to(&inbound.peer_device_id) {
                                self.stop_sending_to(&inbound.peer_device_id, ui);
                            }
                        }
                    }
                    let snap = self.build_local_state_snapshot(ui);
                    if let Some(transport) = self.transport.as_ref() {
                        let _ = transport
                            .send_control(reply_addr, RemoteControlPacket::StateSnapshot(snap));
                    }
                }
                RemoteControlPacket::SetOutputDevice {
                    requester_listen_port,
                    device_id,
                } => {
                    let reply_addr = SocketAddr::new(inbound.peer_addr.ip(), requester_listen_port);
                    if ui.allow_remote_control {
                        self.set_single_output_device(device_id, ui);
                    }
                    let snap = self.build_local_state_snapshot(ui);
                    if let Some(transport) = self.transport.as_ref() {
                        let _ = transport
                            .send_control(reply_addr, RemoteControlPacket::StateSnapshot(snap));
                    }
                }
                RemoteControlPacket::SetPlaybackMuted {
                    requester_listen_port,
                    muted,
                } => {
                    let reply_addr = SocketAddr::new(inbound.peer_addr.ip(), requester_listen_port);
                    if ui.allow_remote_control {
                        ui.master_bus.muted = muted;
                    }
                    let snap = self.build_local_state_snapshot(ui);
                    if let Some(transport) = self.transport.as_ref() {
                        let _ = transport
                            .send_control(reply_addr, RemoteControlPacket::StateSnapshot(snap));
                    }
                }
                RemoteControlPacket::ToggleCaptureApp {
                    requester_listen_port,
                    process_name,
                } => {
                    let reply_addr = SocketAddr::new(inbound.peer_addr.ip(), requester_listen_port);
                    if ui.allow_remote_control
                        && let Some((pid, display_name)) = ui
                            .capturable_apps
                            .iter()
                            .find(|a| a.exe_name.eq_ignore_ascii_case(&process_name))
                            .map(|a| (a.pid, a.app_name.clone()))
                    {
                        self.toggle_capture_app(pid, display_name, ui);
                        if !self.selected_apps.is_empty()
                            && let Some((peer_id, peer_addr)) =
                                self.pending_remote_send_target.clone()
                            && !self.is_sending_to(&peer_id)
                        {
                            self.start_sending_to(&peer_id, peer_addr, ui);
                        }
                    }
                    let snap = self.build_local_state_snapshot(ui);
                    if let Some(transport) = self.transport.as_ref() {
                        let _ = transport
                            .send_control(reply_addr, RemoteControlPacket::StateSnapshot(snap));
                    }
                }
                RemoteControlPacket::SetStreamBitrate {
                    requester_listen_port,
                    bitrate_kbps,
                } => {
                    let reply_addr = SocketAddr::new(inbound.peer_addr.ip(), requester_listen_port);
                    if ui.allow_remote_control
                        && matches!(
                            bitrate_kbps,
                            0 | 64
                                | 128
                                | 192
                                | 320
                                | relay_protocol::media::HIRES_PCM24_BITRATE_KBPS
                        )
                    {
                        ui.master_bus.stream_bitrate_kbps = bitrate_kbps;
                        if let Some(transport) = self.transport.as_ref() {
                            transport.set_target_bitrate_bps(u32::from(bitrate_kbps) * 1_000);
                        }
                    }
                    let snap = self.build_local_state_snapshot(ui);
                    if let Some(transport) = self.transport.as_ref() {
                        let _ = transport
                            .send_control(reply_addr, RemoteControlPacket::StateSnapshot(snap));
                    }
                }
                RemoteControlPacket::SetDenoiseLevel {
                    requester_listen_port,
                    level,
                } => {
                    let reply_addr = SocketAddr::new(inbound.peer_addr.ip(), requester_listen_port);
                    if ui.allow_remote_control {
                        self.outbound_denoise_level
                            .store(DenoiseMode::from_u8(level).as_u8(), Ordering::Relaxed);
                    }
                    let snap = self.build_local_state_snapshot(ui);
                    if let Some(transport) = self.transport.as_ref() {
                        let _ = transport
                            .send_control(reply_addr, RemoteControlPacket::StateSnapshot(snap));
                    }
                }
                RemoteControlPacket::SetTally { tally } => {
                    ui.inbound_tally = tally;
                }
                RemoteControlPacket::Metadata(frame) => {
                    ui.peer_metadata
                        .entry(inbound.peer_device_id.clone())
                        .or_default()
                        .apply(frame);
                }
                RemoteControlPacket::SetVideoSubscription { .. }
                | RemoteControlPacket::RequestKeyframe => {}
                RemoteControlPacket::SetMicEnabled {
                    requester_listen_port,
                    ..
                }
                | RemoteControlPacket::SetInputDevice {
                    requester_listen_port,
                    ..
                }
                | RemoteControlPacket::SetVideoConfig {
                    requester_listen_port,
                    ..
                } => {
                    let reply_addr = SocketAddr::new(inbound.peer_addr.ip(), requester_listen_port);
                    let snap = self.build_local_state_snapshot(ui);
                    if let Some(transport) = self.transport.as_ref() {
                        let _ = transport
                            .send_control(reply_addr, RemoteControlPacket::StateSnapshot(snap));
                    }
                }
            }
        }
        true
    }

    /// Polls rate-limited audio telemetry and projects real levels/metrics into `MediaUiState`.
    /// Returns `true` if any visible audio state changed.
    pub fn poll_and_project(&mut self, ui: &mut MediaUiState) -> bool {
        let mut changed = self.poll_and_handle_remote_control(ui);

        if let Some(mixer) = self.active_mixer.as_ref() {
            for track in &mut ui.mixer_tracks {
                if let Some(lvl) = mixer.level_for(&track.source_id)
                    && (track.base_level_l - lvl).abs() > METER_SILENCE_FLOOR
                {
                    track.base_level_l = lvl;
                    track.base_level_r = lvl;
                    changed = true;
                }
            }
        }

        let (cap_frames, cap_disc, cap_drop, mix_out) = self
            .active_mixer
            .as_ref()
            .map(ActiveMultiAppMixer::debug_totals)
            .unwrap_or((0, 0, 0, 0));
        let (pb_fill_ms, pb_underrun, pb_rebuf, pb_over) = self
            .master_sinks_slot
            .try_lock()
            .ok()
            .map(|list| {
                let mut fill = 0u32;
                let mut und = 0u64;
                let mut rebuf = 0u64;
                let mut over = 0u64;
                for (_, sink) in list.iter() {
                    let s = sink.debug_stats();
                    fill = fill.max(s.ring_fill_ms);
                    und += s.underrun_samples;
                    rebuf += s.rebuffer_count;
                    over += s.overflow_count;
                }
                (fill, und, rebuf, over)
            })
            .unwrap_or((0, 0, 0, 0));
        let stream_dbg = self
            .transport
            .as_ref()
            .map(|t| t.debug_stats())
            .unwrap_or_default();
        let remote_mix_dbg = self.remote_peer_mixer.debug_stats();
        let next_debug = AudioPipelineDebug {
            capture_frames: cap_frames,
            capture_discontinuities: cap_disc,
            capture_dropped: cap_drop,
            mixer_frames_out: mix_out,
            playback_ring_fill_ms: pb_fill_ms,
            playback_underrun_samples: pb_underrun,
            playback_rebuffer_count: pb_rebuf,
            playback_overflow_count: pb_over,
            remote_mix_fill_ms: remote_mix_dbg.fill_ms,
            remote_mix_underruns: remote_mix_dbg.underruns,
            remote_mix_trims: remote_mix_dbg.trims,
            remote_mix_overflows: remote_mix_dbg.overflows,
            tx_clipped_samples: stream_dbg.tx_clipped_samples,
            rx_clipped_samples: stream_dbg.rx_clipped_samples,
            decode_errors: stream_dbg.decode_errors,
            plc_frames: stream_dbg.plc_frames,
            out_of_order_drops: stream_dbg.out_of_order_drops,
        };
        if ui.pipeline_debug != next_debug {
            ui.pipeline_debug = next_debug;
            if ui.show_diagnostics_popover
                || ui.inspector_panel_tab == crate::view_model::InspectorPanelTab::RemoteDevice
            {
                changed = true;
            }
        }
        if let Ok(mut guard) = self.ping_result_slot.try_lock()
            && let Some(status) = guard.take()
        {
            ui.latency_ping_status = status;
            changed = true;
        }

        let Some(transport) = self.transport.as_ref() else {
            return changed;
        };
        self.pending_telemetry.clear();
        transport.poll_telemetry(&mut self.pending_telemetry);

        let now = Instant::now();
        let mut need_sync_controls = false;
        let updates: Vec<AudioTelemetryUpdate> = self.pending_telemetry.drain(..).collect();

        if !updates.is_empty() {
            self.last_telemetry_at = Some(now);
            changed = true;

            for update in updates {
                ui.audio_connection_status = update.status;
                if update.status == AudioConnectionStatus::RejectedUnpaired {
                    ui.audio_error = Some("对方未认可配对凭据，媒体流已被拦截".into());
                    let rejected_id = self
                        .sending_targets
                        .iter()
                        .find(|(_, addr)| **addr == update.peer_addr)
                        .map(|(id, _)| id.clone());
                    if let Some(id) = rejected_id {
                        self.stop_sending_to(&id, ui);
                    }
                }

                if matches!(update.status, AudioConnectionStatus::Connected { .. }) {
                    ui.live_latency_ms = update.metrics.latency_ms;
                    if let Some(ms) = update.metrics.latency_ms {
                        ui.push_latency_sample(ms);
                    }
                    ui.live_bitrate_bps = update.metrics.bitrate_bps;
                    ui.live_packet_loss_ratio = update.metrics.packet_loss_ratio;
                    ui.live_buffer_depth_ms = update.metrics.buffer_depth_ms;
                    ui.live_packets_sent = update.metrics.packets_sent;
                    ui.live_packets_received = update.metrics.packets_received;
                    ui.live_packets_dropped = update.metrics.packets_dropped;

                    if update.is_incoming
                        && let Some(peer_id) = update.peer_device_id.as_deref()
                    {
                        self.incoming_peer_last_seen
                            .insert(peer_id.to_string(), now);
                        let source_id = format!("{peer_id}-mic");
                        if !ui.has_track(&source_id)
                            && self.auto_added_incoming_peers.insert(peer_id.to_string())
                            && ui.ensure_audio_source_track_silent(&source_id)
                        {
                            need_sync_controls = true;
                        }
                        for track in &mut ui.mixer_tracks {
                            if track.kind == AudioSourceKind::PhoneMicrophone
                                && track.source_id == source_id
                            {
                                track.base_level_l = update.level_l;
                                track.base_level_r = update.level_r;
                            }
                        }
                    }
                }
            }
        }

        // Expire each incoming peer independently so simultaneous devices never clobber each other.
        let mut expired_peers = Vec::new();
        self.incoming_peer_last_seen.retain(|peer_id, last_seen| {
            if now.saturating_duration_since(*last_seen) >= TELEMETRY_STALE_TIMEOUT {
                expired_peers.push(peer_id.clone());
                false
            } else {
                true
            }
        });
        if !expired_peers.is_empty() {
            for peer_id in &expired_peers {
                let source_id = format!("{peer_id}-mic");
                for track in &mut ui.mixer_tracks {
                    if track.kind == AudioSourceKind::PhoneMicrophone
                        && track.source_id == source_id
                    {
                        track.base_level_l = 0.0;
                        track.base_level_r = 0.0;
                    }
                }
            }
            changed = true;
        }

        let mut active_peers: Vec<String> = self.incoming_peer_last_seen.keys().cloned().collect();
        active_peers.sort();
        if ui.incoming_audio_peers != active_peers {
            ui.incoming_audio_peers = active_peers;
            changed = true;
        }

        if need_sync_controls {
            self.sync_playback_controls(ui);
        }

        // Clear aggregate live telemetry only when ALL streams (incoming + outbound) go silent.
        if let Some(last) = self.last_telemetry_at
            && now.saturating_duration_since(last) >= TELEMETRY_STALE_TIMEOUT
            && self.incoming_peer_last_seen.is_empty()
        {
            self.last_telemetry_at = None;
            ui.live_latency_ms = None;
            ui.latency_history_ms.clear();
            ui.live_bitrate_bps = None;
            ui.live_packet_loss_ratio = None;
            ui.live_buffer_depth_ms = None;
            return true;
        }

        changed
    }
}

impl Drop for AudioBridge {
    fn drop(&mut self) {
        self.test_tone_enabled.store(false, Ordering::Release);
        if let Some(stop) = self.standalone_tone_stop.take() {
            stop.store(true, Ordering::Release);
        }
        if let Ok(mut guard) = self.quic_tx_slots.lock() {
            guard.clear();
        }
        if let Some(transport) = self.transport.as_ref() {
            transport.stop();
        }
        self.remote_mixer_stop.store(true, Ordering::Release);
        if let Some(worker) = self.remote_mixer_worker.take() {
            let _ = worker.join();
        }
        if let Some(mut mixer) = self.active_mixer.take() {
            mixer.stop();
        }
        if let Ok(mut list) = self.master_sinks_slot.lock() {
            for (_, sink) in list.drain(..) {
                sink.stop();
            }
        }
        if let Some(playback) = self.playback.as_ref() {
            playback.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{FRAME_SAMPLES_INTERLEAVED, RemoteMixChannel, RemoteMixConsumerState};

    #[test]
    fn remote_mix_channel_prebuffers_and_fades_in_smoothly() {
        let ch = RemoteMixChannel::new();
        let mut state = RemoteMixConsumerState::default();
        let frame = vec![0.5f32; FRAME_SAMPLES_INTERLEAVED];

        // Push 3 frames (15 ms) -> below 20 ms pre-buffer threshold, should not emit yet.
        for _ in 0..3 {
            assert!(ch.push(&frame));
        }
        let mut out = vec![0.0f32; FRAME_SAMPLES_INTERLEAVED];
        assert!(!ch.mix_next_frame(&mut out, &mut state));
        assert!(out.iter().all(|&s| s == 0.0));

        // 4th frame reaches 20 ms -> emits with smooth 2 ms fade-in starting at 0.0.
        assert!(ch.push(&frame));
        assert!(ch.mix_next_frame(&mut out, &mut state));
        assert!(out[0].abs() < 1e-4, "expected fade-in start near 0.0");
        assert!(
            (out[FRAME_SAMPLES_INTERLEAVED - 1] - 0.5).abs() < 1e-4,
            "expected steady 0.5 after 2 ms fade-in"
        );
        assert_eq!(ch.debug_stats().underruns, 0);
    }

    #[test]
    fn remote_mix_channel_crossfades_high_water_trim_and_fades_out_on_underrun() {
        let ch = RemoteMixChannel::new();
        let mut state = RemoteMixConsumerState::default();

        // Push 14 frames (70 ms > 60 ms high-water) of constant 0.4 signal -> triggers crossfade trim.
        let frame = vec![0.4f32; FRAME_SAMPLES_INTERLEAVED];
        for _ in 0..14 {
            assert!(ch.push(&frame));
        }
        let mut out = vec![0.0f32; FRAME_SAMPLES_INTERLEAVED];
        assert!(ch.mix_next_frame(&mut out, &mut state));
        assert_eq!(ch.debug_stats().trims, 1);
        assert!(ch.debug_stats().fill_ms <= 30);

        // Drain remaining frames until underrun occurs, verifying smooth exponential decay.
        let mut saw_underrun = false;
        for _ in 0..10 {
            out.fill(0.0);
            if ch.mix_next_frame(&mut out, &mut state) && ch.debug_stats().underruns > 0 {
                saw_underrun = true;
                // Underrun decays smoothly toward zero rather than jumping discontinuously.
                assert!(out[0] > out[FRAME_SAMPLES_INTERLEAVED - 1]);
                break;
            }
        }
        assert!(saw_underrun);
        assert!(
            state.buffering,
            "full dry frame should re-engage 20 ms pre-buffer"
        );
    }

    #[test]
    fn remote_peer_mixer_sums_two_concurrent_devices_simultaneously() {
        use std::collections::HashMap;

        use super::RemotePeerMixer;

        let mixer = RemotePeerMixer::new();
        let entry_a = mixer.get_or_insert_peer("ios-phone-a").unwrap();
        let entry_b = mixer.get_or_insert_peer("win-laptop-b").unwrap();
        entry_a.control.set(1.0, false, false, true, true);
        entry_b.control.set(1.0, false, false, false, true);

        let frame_a = vec![0.25f32; FRAME_SAMPLES_INTERLEAVED];
        let frame_b = vec![0.35f32; FRAME_SAMPLES_INTERLEAVED];
        // Pre-buffer 4 frames (20 ms) for both peers simultaneously.
        for _ in 0..4 {
            assert!(mixer.push_peer_samples("ios-phone-a", &frame_a));
            assert!(mixer.push_peer_samples("win-laptop-b", &frame_b));
        }

        let mut states: HashMap<String, RemoteMixConsumerState> = HashMap::new();
        let mut master = vec![0.0f32; FRAME_SAMPLES_INTERLEAVED];
        let mut monitor = vec![0.0f32; FRAME_SAMPLES_INTERLEAVED];
        let (any_master, any_monitor) =
            mixer.mix_all_peers_into(&mut master, &mut monitor, &mut states);

        assert!(any_master);
        assert!(any_monitor);
        // After 2 ms fade-in tail, master sums BOTH peers (0.25 + 0.35 = 0.60) while monitor gets only peer A (0.25).
        assert!(
            (master[FRAME_SAMPLES_INTERLEAVED - 1] - 0.60).abs() < 1e-3,
            "expected summed master 0.60, got {}",
            master[FRAME_SAMPLES_INTERLEAVED - 1]
        );
        assert!(
            (monitor[FRAME_SAMPLES_INTERLEAVED - 1] - 0.25).abs() < 1e-3,
            "expected peer-A-only monitor 0.25, got {}",
            monitor[FRAME_SAMPLES_INTERLEAVED - 1]
        );
    }
}

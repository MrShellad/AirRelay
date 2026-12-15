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
    virtual_mic::{VirtualMicBackendKind, VirtualMicSink},
};
use relay_protocol::{
    control::{
        MetadataFrame, PeerAudioStateSnapshot, RemoteAppSource, RemoteControlPacket,
        RemoteOutputDevice, TallyState,
    },
    discovery::DeviceId,
    media::{
        DEFAULT_CHANNELS, DEFAULT_SAMPLE_RATE_HZ, PCM_FRAME_DURATION_MS, PCM_SAMPLES_PER_CHANNEL,
    },
};
use relay_transport::{QuinnAudioTransport, RemoteControlInbound};
use relay_windows::{
    NativeDriverVirtualMicSink, WasapiAudioPlayback, WasapiLoopbackCapture,
    probe_virtual_mic_status, record_default_mic_for_ping,
};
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

// Mixer implementations share the application-level ports and state in this module.
type NativeVmicSlot = Arc<Mutex<Option<Arc<NativeDriverVirtualMicSink>>>>;

include!("audio_bridge/remote_mixer.rs");
include!("audio_bridge/local_mixer.rs");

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
    native_vmic_sink: NativeVmicSlot,
    mixer_active: Arc<AtomicBool>,
    test_tone_enabled: Arc<AtomicBool>,
    ping_trigger: Arc<AtomicBool>,
    outbound_denoise_level: Arc<AtomicU8>,
    ping_result_slot: Arc<Mutex<Option<LatencyPingStatus>>>,
    standalone_tone_stop: Option<Arc<AtomicBool>>,
    selected_apps: Vec<AudioCaptureTarget>,
    /// Paired devices selected/armed in Output Routes (persisted across master remote gate toggles).
    selected_remote_targets: HashMap<String, SocketAddr>,
    /// Paired devices currently receiving active QUIC outbound audio streams.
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
    /// Last `want_peer_send` value applied per remote peer so repeated `ApplyRole` packets
    /// carrying unchanged `want_peer_send` (e.g. when only `want_peer_play` toggles) never
    /// echo-loop or override the local user's Output Route / Master Remote toggle.
    last_remote_requested_send: HashMap<String, bool>,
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
        let native_vmic_sink: NativeVmicSlot = Arc::new(Mutex::new(None));
        let remote_peer_mixer = Arc::new(RemotePeerMixer::new());
        let mixer_active = Arc::new(AtomicBool::new(false));
        let remote_mixer_stop = Arc::new(AtomicBool::new(false));
        let remote_mixer_worker = {
            let mixer_for_thread = Arc::clone(&remote_peer_mixer);
            let monitor_for_thread = playback.clone();
            let master_for_thread = Arc::clone(&master_sinks_slot);
            let native_vmic_for_thread = Arc::clone(&native_vmic_sink);
            let active_for_thread = Arc::clone(&mixer_active);
            let stop_for_thread = Arc::clone(&remote_mixer_stop);
            thread::Builder::new()
                .name("airrelay-remote-mixer".into())
                .spawn(move || {
                    run_standalone_remote_mixer(
                        mixer_for_thread,
                        monitor_for_thread,
                        master_for_thread,
                        native_vmic_for_thread,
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
            native_vmic_sink,
            mixer_active,
            test_tone_enabled: Arc::new(AtomicBool::new(false)),
            ping_trigger: Arc::new(AtomicBool::new(false)),
            outbound_denoise_level: Arc::new(AtomicU8::new(0)),
            ping_result_slot: Arc::new(Mutex::new(None)),
            standalone_tone_stop: None,
            selected_apps: Vec::new(),
            selected_remote_targets: HashMap::new(),
            sending_targets: HashMap::new(),
            pending_remote_send_target: None,
            native_icons: HashMap::new(),
            pending_telemetry: Vec::with_capacity(16),
            pending_control: Vec::with_capacity(8),
            last_telemetry_at: None,
            incoming_peer_last_seen: HashMap::new(),
            auto_added_incoming_peers: HashSet::new(),
            probe_sent_at: HashMap::new(),
            last_remote_requested_send: HashMap::new(),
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
            .selected_remote_targets
            .keys()
            .chain(self.sending_targets.keys())
            .filter(|id| !paired_ids.iter().any(|p| p == *id))
            .cloned()
            .collect();
        for id in stale {
            self.stop_sending_to(&id, ui);
            self.last_remote_requested_send.remove(&id);
        }
        self.last_remote_requested_send
            .retain(|id, _| paired_ids.iter().any(|p| p == id));
    }

    /// Updates available Windows render output devices scanned on a background thread
    /// and opens any enabled output selections that are currently connected.
    pub fn apply_refreshed_output_devices(
        &mut self,
        devices: Vec<AudioOutputDeviceEntry>,
        ui: &mut MediaUiState,
    ) {
        ui.output_devices = devices;
        let desired: Vec<String> = ui
            .master_output_device_ids
            .iter()
            .filter(|id| ui.enabled_local_output_device_ids.contains(*id))
            .cloned()
            .collect();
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
        self.sync_virtual_mic_backend(ui);

        // First-launch VB-Cable detection & auto-attach closure.
        let has_virtual_cable = ui.virtual_mic_status.bridge_device_count > 0;
        if has_virtual_cable {
            if ui.show_vbcable_guide_modal {
                ui.show_vbcable_guide_modal = false;
                ui.vbcable_guide_dismissed = true;
                let any_vmic_enabled = ui
                    .output_devices
                    .iter()
                    .any(|d| d.is_virtual && ui.is_local_output_enabled(&d.id));
                if !any_vmic_enabled
                    && let Some(first_vmic_id) = ui
                        .output_devices
                        .iter()
                        .find(|d| d.is_virtual)
                        .map(|d| d.id.clone())
                {
                    self.select_local_output_device(first_vmic_id.clone(), ui);
                    self.set_local_output_device_enabled(first_vmic_id, true, ui);
                }
                ui.settings_notice = Some("已检测到虚拟声卡并自动接入虚拟麦克风".into());
            }
        } else if !ui.vbcable_probe_completed && !ui.vbcable_guide_dismissed {
            ui.show_vbcable_guide_modal = true;
        }
        ui.vbcable_probe_completed = true;
    }

    /// Re-probes host virtual microphone drivers (native SysVAD IPC + third-party virtual cables),
    /// activates or releases the native IPC sink according to `ui.virtual_mic_backend`, and
    /// projects an immutable `VirtualMicStatusSnapshot` into `MediaUiState`.
    pub fn sync_virtual_mic_backend(&self, ui: &mut MediaUiState) {
        let effective_pref = if crate::view_model::SHOW_NATIVE_VMIC_UI {
            ui.virtual_mic_backend
        } else {
            VirtualMicBackendKind::ThirdPartyBridge
        };
        let wants_native = matches!(
            effective_pref,
            VirtualMicBackendKind::Auto | VirtualMicBackendKind::NativeDriver
        );
        if let Ok(mut slot) = self.native_vmic_sink.lock() {
            if wants_native {
                if slot.is_none()
                    && let Ok(native) = NativeDriverVirtualMicSink::open_default()
                {
                    *slot = Some(Arc::new(native));
                }
            } else if let Some(prev) = slot.take() {
                prev.stop();
            }
        }

        let active_bridge_names: Vec<String> = ui
            .output_devices
            .iter()
            .filter(|d| d.is_virtual && ui.is_local_output_enabled(&d.id))
            .map(|d| d.name.clone())
            .collect();

        let active_native = self
            .native_vmic_sink
            .lock()
            .ok()
            .and_then(|slot| slot.clone());
        ui.virtual_mic_status = probe_virtual_mic_status(
            effective_pref,
            &ui.output_devices,
            active_native.as_deref().map(|s| s as &dyn VirtualMicSink),
            &active_bridge_names,
        );
    }

    /// Adds a Windows audio output device to the Selected Output Routes list without
    /// immediately enabling its playback sink.
    pub fn select_local_output_device(&mut self, device_id: String, ui: &mut MediaUiState) {
        if !ui.master_output_device_ids.contains(&device_id) {
            ui.master_output_device_ids.push(device_id);
        }
        ui.audio_error = None;
    }

    /// Removes a Windows audio output device from the Selected Output Routes list only if
    /// it is currently disabled (must be turned off via its enable toggle first).
    pub fn deselect_local_output_device(&mut self, device_id: &str, ui: &mut MediaUiState) {
        if ui.is_local_output_enabled(device_id) {
            return;
        }
        ui.master_output_device_ids.retain(|id| id != device_id);
        ui.audio_error = None;
    }

    /// Enables or disables a local Windows audio output device while preserving its
    /// membership in the Selected Output Routes list when disabled.
    pub fn set_local_output_device_enabled(
        &mut self,
        device_id: String,
        enabled: bool,
        ui: &mut MediaUiState,
    ) {
        if enabled {
            if !ui.master_output_device_ids.contains(&device_id) {
                ui.master_output_device_ids.push(device_id.clone());
            }
            let already_open = self
                .master_sinks_slot
                .lock()
                .map(|list| list.iter().any(|(open_id, _)| open_id == &device_id))
                .unwrap_or(false);
            if already_open {
                ui.enabled_local_output_device_ids.insert(device_id);
                ui.audio_error = None;
            } else {
                self.open_master_output_sink(device_id, ui);
            }
        } else {
            let removed_sink = self.master_sinks_slot.lock().ok().and_then(|mut list| {
                list.iter()
                    .position(|(id, _)| id == &device_id)
                    .map(|idx| list.remove(idx).1)
            });
            if let Some(sink) = removed_sink {
                sink.stop();
            }
            ui.enabled_local_output_device_ids.remove(&device_id);
            ui.audio_error = None;
        }
    }

    /// Toggles a Windows audio output device on/off in the multi-output Master Bus.
    pub fn toggle_master_output_device(&mut self, device_id: String, ui: &mut MediaUiState) {
        if ui.master_output_device_ids.contains(&device_id) {
            self.set_local_output_device_enabled(device_id.clone(), false, ui);
            ui.master_output_device_ids.retain(|id| id != &device_id);
            return;
        }
        self.set_local_output_device_enabled(device_id, true, ui);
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
        ui.enabled_local_output_device_ids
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
                    ui.master_output_device_ids.push(device_id.clone());
                }
                ui.enabled_local_output_device_ids.insert(device_id);
                ui.audio_error = None;
            }
            Err(err) => {
                ui.enabled_local_output_device_ids.remove(&device_id);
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
            Arc::clone(&self.native_vmic_sink),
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

    /// Returns whether `device_id` is currently selected/armed in Output Routes.
    pub fn is_sending_to(&self, device_id: &str) -> bool {
        self.selected_remote_targets.contains_key(device_id)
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

    /// Selects/adds `device_id` as a remote Output Track in Output Routes without
    /// immediately enabling it (user enables via the route's enable button, and Master Bus
    /// `remote_enabled` gates actual QUIC streaming).
    pub fn start_sending_to(
        &mut self,
        device_id: &str,
        target_addr: SocketAddr,
        ui: &mut MediaUiState,
    ) {
        if !ui.paired_device_ids.iter().any(|id| id == device_id) {
            ui.audio_connection_status = AudioConnectionStatus::RejectedUnpaired;
            ui.audio_error = Some("未配对设备已拦截：仅允许向已配对设备推送音频".into());
            return;
        }

        self.selected_remote_targets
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

    /// Removes `device_id` from Selected Output Routes only if it is currently disabled
    /// (must be turned off via its enable button before clicking the device to deselect).
    pub fn deselect_remote_output_route(&mut self, device_id: &str, ui: &mut MediaUiState) {
        if ui.is_remote_output_enabled(device_id) {
            return;
        }
        self.selected_remote_targets.remove(device_id);
        ui.audio_streaming_target_ids.retain(|id| id != device_id);
        ui.audio_error = None;
    }

    /// Enables or disables a remote Output Track while preserving its membership in
    /// Selected Output Routes when disabled.
    pub fn set_remote_output_route_enabled(
        &mut self,
        device_id: &str,
        target_addr: SocketAddr,
        enabled: bool,
        ui: &mut MediaUiState,
    ) {
        self.set_remote_output_route_enabled_internal(device_id, target_addr, enabled, ui, true);
    }

    fn set_remote_output_route_enabled_internal(
        &mut self,
        device_id: &str,
        target_addr: SocketAddr,
        enabled: bool,
        ui: &mut MediaUiState,
        notify_peer: bool,
    ) {
        if enabled {
            if !ui.paired_device_ids.iter().any(|id| id == device_id) {
                ui.audio_connection_status = AudioConnectionStatus::RejectedUnpaired;
                ui.audio_error = Some("未配对设备已拦截：仅允许向已配对设备推送音频".into());
                return;
            }
            self.selected_remote_targets
                .insert(device_id.to_string(), target_addr);
            if !ui
                .audio_streaming_target_ids
                .iter()
                .any(|id| id == device_id)
            {
                ui.audio_streaming_target_ids.push(device_id.to_string());
            }
            ui.enabled_remote_output_device_ids
                .insert(device_id.to_string());
            ui.audio_error = None;
            if ui.master_bus.remote_enabled {
                self.activate_remote_stream_for_internal(device_id, target_addr, ui, notify_peer);
            }
        } else {
            ui.enabled_remote_output_device_ids.remove(device_id);
            self.deactivate_remote_stream_for_internal(device_id, ui, notify_peer);
        }
    }

    /// Starts the actual QUIC outbound stream to `device_id` and notifies the peer `want_peer_play = true`.
    fn activate_remote_stream_for(
        &mut self,
        device_id: &str,
        target_addr: SocketAddr,
        ui: &mut MediaUiState,
    ) -> bool {
        self.activate_remote_stream_for_internal(device_id, target_addr, ui, true)
    }

    fn activate_remote_stream_for_internal(
        &mut self,
        device_id: &str,
        target_addr: SocketAddr,
        ui: &mut MediaUiState,
        notify_peer: bool,
    ) -> bool {
        // Idempotent guard: never tear down & recreate an already-active identical stream
        // (avoids spurious mute/unmute flicker and bidirectional ApplyRole ping-pong).
        if self.sending_targets.get(device_id) == Some(&target_addr) {
            return true;
        }
        if self.sending_targets.contains_key(device_id) {
            self.deactivate_remote_stream_for_internal(device_id, ui, false);
        }

        if self.selected_apps.is_empty() {
            ui.audio_error = Some("请先点击「添加音源」选择要采集的应用".into());
            ui.show_capture_source_popover = true;
            return false;
        }

        if self.transport.is_none() {
            ui.audio_error = Some("QUIC 音频传输端口未就绪".into());
            return false;
        }

        if self.active_mixer.is_none() {
            self.rebuild_live_mixer(ui);
            if self.active_mixer.is_none() {
                return false;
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
            return false;
        }

        self.sending_targets
            .insert(device_id.to_string(), target_addr);
        if notify_peer {
            let want_peer_send = ui.has_track(&format!("{device_id}-mic"));
            self.sync_remote_track_directions(target_addr, want_peer_send, true);
        }
        ui.audio_error = None;
        true
    }

    /// Stops the actual QUIC outbound stream to `device_id` without removing it from Output Routes.
    fn deactivate_remote_stream_for_internal(
        &mut self,
        device_id: &str,
        ui: &mut MediaUiState,
        notify_peer: bool,
    ) {
        if let Ok(mut guard) = self.quic_tx_slots.lock() {
            guard.retain(|(id, _, _)| id != device_id);
        }
        if let Some(addr) = self.sending_targets.remove(device_id) {
            if let Some(transport) = self.transport.as_ref() {
                transport.stop_sending_to(addr);
            }
            if notify_peer {
                let want_peer_send = ui.has_track(&format!("{device_id}-mic"));
                self.sync_remote_track_directions(addr, want_peer_send, false);
            }
        }
        if self.sending_targets.is_empty() && ui.incoming_audio_peers.is_empty() {
            ui.audio_connection_status = AudioConnectionStatus::Idle;
        }
    }

    /// Master Bus remote switch: starts or stops actual QUIC streaming to all enabled
    /// Output Routes without altering which remote devices are selected or enabled.
    pub fn set_remote_master_enabled(&mut self, enabled: bool, ui: &mut MediaUiState) {
        if enabled {
            let targets: Vec<(String, SocketAddr)> = self
                .selected_remote_targets
                .iter()
                .filter(|(id, _)| ui.enabled_remote_output_device_ids.contains(*id))
                .map(|(id, addr)| (id.clone(), *addr))
                .collect();
            if targets.is_empty() {
                ui.master_bus.remote_enabled = true;
                ui.audio_error = None;
                return;
            }
            if self.selected_apps.is_empty() {
                ui.master_bus.remote_enabled = false;
                ui.audio_error = Some("请先点击「添加音源」选择要采集的应用".into());
                ui.show_capture_source_popover = true;
                return;
            }
            ui.master_bus.remote_enabled = true;
            for (dev_id, addr) in targets {
                self.activate_remote_stream_for(&dev_id, addr, ui);
            }
        } else {
            ui.master_bus.remote_enabled = false;
            if let Ok(mut guard) = self.quic_tx_slots.lock() {
                guard.clear();
            }
            if let Some(transport) = self.transport.as_ref() {
                transport.stop_sending();
            }
            let stopped_targets: Vec<(String, SocketAddr)> = self.sending_targets.drain().collect();
            for (dev_id, addr) in stopped_targets {
                let want_peer_send = ui.has_track(&format!("{dev_id}-mic"));
                self.sync_remote_track_directions(addr, want_peer_send, false);
            }
            if ui.incoming_audio_peers.is_empty() {
                ui.audio_connection_status = AudioConnectionStatus::Idle;
            }
        }
    }

    /// Removes a single paired device from Output Routes and stops its active outbound stream if any.
    pub fn stop_sending_to(&mut self, device_id: &str, ui: &mut MediaUiState) {
        self.stop_sending_to_internal(device_id, ui, true);
    }

    fn stop_sending_to_internal(
        &mut self,
        device_id: &str,
        ui: &mut MediaUiState,
        notify_peer: bool,
    ) {
        self.selected_remote_targets.remove(device_id);
        ui.audio_streaming_target_ids.retain(|id| id != device_id);
        ui.enabled_remote_output_device_ids.remove(device_id);
        self.deactivate_remote_stream_for_internal(device_id, ui, notify_peer);
    }

    /// Clears all selected remote Output Routes and stops all active outbound QUIC streams.
    pub fn stop_sending(&mut self, ui: &mut MediaUiState) {
        self.selected_remote_targets.clear();
        ui.audio_streaming_target_ids.clear();
        ui.enabled_remote_output_device_ids.clear();
        if let Ok(mut guard) = self.quic_tx_slots.lock() {
            guard.clear();
        }
        if let Some(transport) = self.transport.as_ref() {
            transport.stop_sending();
        }
        let stopped_targets: Vec<(String, SocketAddr)> = self.sending_targets.drain().collect();
        for (dev_id, addr) in stopped_targets {
            let want_peer_send = ui.has_track(&format!("{dev_id}-mic"));
            self.sync_remote_track_directions(addr, want_peer_send, false);
        }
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
        let buffer_ms = ui.master_bus.output_buffer_ms;
        if let Ok(list) = self.master_sinks_slot.try_lock() {
            for (_, sink) in list.iter() {
                sink.set_prebuffer_ms(buffer_ms);
            }
        }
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

    /// Notifies a paired peer of the independent NDI-style input (`want_peer_send`)
    /// and output (`want_peer_play`) track states over the reliable QUIC control channel.
    fn sync_remote_track_directions(
        &self,
        target_addr: SocketAddr,
        want_peer_send: bool,
        want_peer_play: bool,
    ) {
        let port = self.local_listen_port();
        if port == 0 {
            return;
        }
        if let Some(transport) = self.transport.as_ref() {
            let _ = transport.send_control(
                target_addr,
                RemoteControlPacket::ApplyRole {
                    requester_listen_port: port,
                    want_peer_send,
                    want_peer_play,
                },
            );
        }
    }

    /// Activates a paired device's **Input Track** into the local mixer and subscribes
    /// to its audio stream over QUIC (preserving its independent Output Route state).
    pub fn enable_device_input_track(
        &mut self,
        peer_device_id: &str,
        target_addr: Option<SocketAddr>,
        ui: &mut MediaUiState,
    ) {
        let source_id = format!("{peer_device_id}-mic");
        ui.active_mixer_tab = MixerTab::Devices;
        ui.add_audio_source_by_id(&source_id);
        if let Some(track) = ui
            .mixer_tracks
            .iter_mut()
            .find(|t| t.source_id == source_id)
        {
            track.muted = false;
            track.route.virtual_mic = true;
        }
        if let Some(addr) = target_addr
            && ui.paired_device_ids.iter().any(|id| id == peer_device_id)
        {
            let want_peer_play = self.sending_targets.contains_key(peer_device_id);
            self.sync_remote_track_directions(addr, true, want_peer_play);
        }
    }

    /// Removes a paired device's **Input Track** from the local mixer and unsubscribes
    /// from its audio stream over QUIC (preserving its independent Output Route state).
    pub fn disable_device_input_track(
        &mut self,
        peer_device_id: &str,
        target_addr: Option<SocketAddr>,
        ui: &mut MediaUiState,
    ) {
        let source_id = format!("{peer_device_id}-mic");
        ui.remove_audio_track(&source_id);
        self.auto_added_incoming_peers.remove(peer_device_id);
        if let Some(addr) = target_addr
            && ui.paired_device_ids.iter().any(|id| id == peer_device_id)
        {
            let want_peer_play = self.sending_targets.contains_key(peer_device_id);
            self.sync_remote_track_directions(addr, false, want_peer_play);
        }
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
                        let source_id = format!("{}-mic", inbound.peer_device_id);
                        if want_peer_play {
                            if !ui.has_track(&source_id) {
                                ui.add_audio_source_by_id(&source_id);
                            }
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
                        } else if let Some(track) = ui
                            .mixer_tracks
                            .iter_mut()
                            .find(|t| t.source_id == source_id)
                        {
                            track.muted = true;
                        }

                        // Edge-trigger `want_peer_send` and NEVER echo `ApplyRole` back (`notify_peer = false`)
                        // so bidirectional PC↔PC input+output routing never enters a control ping-pong loop
                        // or overrides the local user's Output Route / Master Remote toggle.
                        let prev_send_req = self
                            .last_remote_requested_send
                            .insert(inbound.peer_device_id.clone(), want_peer_send);
                        if prev_send_req != Some(want_peer_send) {
                            if want_peer_send {
                                self.pending_remote_send_target =
                                    Some((inbound.peer_device_id.clone(), reply_addr));
                                if !self.selected_apps.is_empty()
                                    && self.sending_targets.get(&inbound.peer_device_id)
                                        != Some(&reply_addr)
                                {
                                    ui.master_bus.remote_enabled = true;
                                    self.set_remote_output_route_enabled_internal(
                                        &inbound.peer_device_id,
                                        reply_addr,
                                        true,
                                        ui,
                                        false,
                                    );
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
                                    self.stop_sending_to_internal(
                                        &inbound.peer_device_id,
                                        ui,
                                        false,
                                    );
                                }
                            }
                        }
                        self.sync_playback_controls(ui);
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

    #[test]
    fn bidirectional_apply_role_does_not_echo_or_override_local_remote_toggle() {
        use std::net::{IpAddr, Ipv4Addr, SocketAddr};

        use relay_protocol::{control::RemoteControlPacket, discovery::DeviceId};

        use super::{AudioBridge, AudioSourceEntry, AudioSourceKind, MediaUiState};

        let mut bridge_a = AudioBridge::start(
            0,
            DeviceId::new("pc-a").unwrap(),
            vec![DeviceId::new("pc-b").unwrap()],
        );
        let mut bridge_b = AudioBridge::start(
            0,
            DeviceId::new("pc-b").unwrap(),
            vec![DeviceId::new("pc-a").unwrap()],
        );
        let port_a = bridge_a.local_listen_port();
        let port_b = bridge_b.local_listen_port();
        assert!(port_a > 0 && port_b > 0);
        let addr_a = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port_a);
        let addr_b = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port_b);

        let mut ui_a = MediaUiState::default();
        ui_a.paired_device_ids.push("pc-b".into());
        ui_a.audio_sources.push(AudioSourceEntry {
            source_id: "pc-b-mic".into(),
            device_name: "PC-B".into(),
            source_label: "设备音频".into(),
            kind: AudioSourceKind::PhoneMicrophone,
            base_level_l: 0.0,
            base_level_r: 0.0,
        });
        ui_a.add_audio_source_by_id("pc-b-mic");

        let mut ui_b = MediaUiState::default();
        ui_b.paired_device_ids.push("pc-a".into());
        ui_b.audio_sources.push(AudioSourceEntry {
            source_id: "pc-a-mic".into(),
            device_name: "PC-A".into(),
            source_label: "设备音频".into(),
            kind: AudioSourceKind::PhoneMicrophone,
            base_level_l: 0.0,
            base_level_r: 0.0,
        });
        ui_b.add_audio_source_by_id("pc-a-mic");

        // Both PCs send ApplyRole(want_peer_send=true, want_peer_play=true) to each other.
        bridge_a
            .transport
            .as_ref()
            .unwrap()
            .send_control(
                addr_b,
                RemoteControlPacket::ApplyRole {
                    requester_listen_port: port_a,
                    want_peer_send: true,
                    want_peer_play: true,
                },
            )
            .unwrap();
        bridge_b
            .transport
            .as_ref()
            .unwrap()
            .send_control(
                addr_a,
                RemoteControlPacket::ApplyRole {
                    requester_listen_port: port_b,
                    want_peer_send: true,
                    want_peer_play: true,
                },
            )
            .unwrap();

        // Pump both control loops for 150 ms; they must settle cleanly without ping-ponging.
        let mut a_control_ticks = 0u32;
        let mut b_control_ticks = 0u32;
        for _ in 0..15 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            if bridge_a.poll_and_handle_remote_control(&mut ui_a) {
                a_control_ticks += 1;
            }
            if bridge_b.poll_and_handle_remote_control(&mut ui_b) {
                b_control_ticks += 1;
            }
        }
        assert!(
            a_control_ticks <= 3 && b_control_ticks <= 3,
            "control ping-pong detected: a={a_control_ticks}, b={b_control_ticks}"
        );

        // User on PC-A turns OFF Master Remote switch; PC-B later sending ApplyRole with
        // unchanged want_peer_send=true & want_peer_play=false must NOT flip PC-A back ON.
        bridge_a.set_remote_master_enabled(false, &mut ui_a);
        assert!(!ui_a.master_bus.remote_enabled);

        bridge_b
            .transport
            .as_ref()
            .unwrap()
            .send_control(
                addr_a,
                RemoteControlPacket::ApplyRole {
                    requester_listen_port: port_b,
                    want_peer_send: true,
                    want_peer_play: false,
                },
            )
            .unwrap();
        for _ in 0..8 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            bridge_a.poll_and_handle_remote_control(&mut ui_a);
            bridge_b.poll_and_handle_remote_control(&mut ui_b);
        }
        assert!(
            !ui_a.master_bus.remote_enabled,
            "remote peer toggling want_peer_play must not re-enable local master remote switch"
        );
    }
}

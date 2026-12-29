//! Safe Rust orchestration engine for the AirRelay iOS client.
//!
//! Architecture boundaries:
//! - Reuses `relay-protocol`, `relay-core`, and `relay-transport` (without `mdns-sd`).
//! - Never depends on UI frameworks or platform-specific Apple APIs.
//! - Isolates hot-path microphone frame ingest in a dedicated lock-avoiding `AudioIngestSlot`
//!   so UI snapshot polling never contends with audio capture threads.

#![forbid(unsafe_code)]

use std::{
    collections::HashMap,
    f32::consts::TAU,
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use relay_core::{
    audio::{AudioConnectionStatus, AudioPlaybackSink, AudioTelemetryUpdate},
    pairing::{
        PairedDeviceRecord, PairedDeviceStore, PairingCodeGenerator, PairingOutcome,
        PairingStateMachine, PairingTransportEvent, PairingTransportPort,
    },
    remote_control::RemoteDirectionArbiter,
};
use relay_protocol::{
    control::{MetadataFrame, MetadataPayload, RemoteControlPacket, RemoteInputDevice, TallyState},
    discovery::{DEFAULT_SERVICE_PORT, DeviceId, DeviceKind, PeerCapabilities, TransportHint},
    media::{AudioCodec, PCM_SAMPLES_PER_CHANNEL},
    pairing::{DEFAULT_PAIRING_TTL_MS, PeerFingerprint},
};
use relay_transport::{
    JsonPairedDeviceStore, LanPairingTransport, QuinnAudioTransport, RemoteControlInbound,
    SystemPairingCodeGenerator,
};

pub use crate::{
    audio_slots::{
        AUDIO_TX_QUEUE_CAPACITY, AudioIngestSlot, AudioPushOutcome, AudioReceiveSlot,
        FRAME_SAMPLES_INTERLEAVED,
    },
    snapshot::{
        IosActivePairingView, IosCoreConfig, IosCoreSnapshot, IosDiscoveredPeerView,
        IosPairedDeviceView, IosReceivingStatusView, IosRemoteMicControlView,
        IosRemotePlaybackControlView, IosRemoteVideoControlView, IosStreamingStatusView,
    },
};
use crate::{
    pairing_flow::DiscoveredPeerRecord,
    snapshot::{codec_label, compute_ios_peer_online},
};

/// Bonjour service type string expected by Apple `NWBrowser` / `NWListener` (without `.local.`).
pub const APPLE_BONJOUR_SERVICE_TYPE: &str = "_airrelay._udp";

/// Telemetry staleness timeout when no outbound updates arrive.
const TELEMETRY_STALE_TIMEOUT: Duration = Duration::from_millis(1_000);

pub struct IosAudioEngine {
    pub(crate) local_device_id: DeviceId,
    pub(crate) local_device_name: String,
    pub(crate) local_device_kind: DeviceKind,
    pub(crate) service_port: u16,
    pub(crate) transport_hint: TransportHint,
    pub(crate) pairing_state: PairingStateMachine,
    pub(crate) code_generator: SystemPairingCodeGenerator,
    pub(crate) pairing_transport: LanPairingTransport,
    pub(crate) store: Option<JsonPairedDeviceStore>,
    pub(crate) audio_transport: QuinnAudioTransport,
    pub(crate) ingest_slot: Arc<AudioIngestSlot>,
    pub(crate) receive_slot: Arc<AudioReceiveSlot>,
    pub(crate) discovered: HashMap<String, DiscoveredPeerRecord>,
    pub(crate) streaming_target_device_id: Option<String>,
    pub(crate) streaming_target_addr: Option<SocketAddr>,
    pub(crate) stream_bitrate_kbps: u16,
    pub(crate) encrypted_transport: bool,
    pub(crate) test_tone_stop: Option<Arc<AtomicBool>>,
    pub(crate) test_tone_worker: Option<JoinHandle<()>>,
    pub(crate) last_connection_status: Option<AudioConnectionStatus>,
    pub(crate) last_telemetry: Option<(AudioTelemetryUpdate, Instant)>,
    pub(crate) last_incoming_telemetry: Option<(AudioTelemetryUpdate, Instant)>,
    pub(crate) last_control_seen: HashMap<String, Instant>,
    pub(crate) local_input_devices: Vec<RemoteInputDevice>,
    pub(crate) selected_input_device_id: Option<String>,
    pub(crate) allow_remote_control: bool,
    pub(crate) remote_mic_control: IosRemoteMicControlView,
    pub(crate) remote_playback_control: IosRemotePlaybackControlView,
    pub(crate) remote_video_control: IosRemoteVideoControlView,
    /// Shared edge-triggered arbiter for inbound `ApplyRole` direction changes.
    pub(crate) direction_arbiter: RemoteDirectionArbiter,
    pub(crate) inbound_tally: TallyState,
    pub(crate) last_error: Option<String>,
    pub(crate) pending_pairing_events: Vec<PairingTransportEvent>,
    pub(crate) pending_telemetry: Vec<AudioTelemetryUpdate>,
    pub(crate) pending_control: Vec<RemoteControlInbound>,
    pub(crate) epoch: Instant,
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
            direction_arbiter: RemoteDirectionArbiter::new(),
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

    pub(crate) fn now_ms(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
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
        self.broadcast_local_state_to_paired_peers();
        Ok(())
    }

    /// Stops any active outbound microphone stream immediately.
    pub fn stop_mic_stream(&mut self) {
        let was_streaming = self.streaming_target_device_id.is_some();
        self.set_test_tone_enabled(false);
        self.ingest_slot.clear_sender();
        self.audio_transport.stop_sending();
        self.streaming_target_device_id = None;
        self.streaming_target_addr = None;
        self.last_connection_status = None;
        self.last_telemetry = None;
        if was_streaming {
            self.broadcast_local_state_to_paired_peers();
        }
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
        let changed = self.stream_bitrate_kbps != normalized;
        self.stream_bitrate_kbps = normalized;
        self.audio_transport
            .set_target_bitrate_bps(u32::from(normalized) * 1_000);
        if changed {
            self.broadcast_local_state_to_paired_peers();
        }
    }

    /// Enables or disables playing back incoming audio received from paired PCs.
    pub fn set_playback_enabled(&mut self, enabled: bool) {
        let changed = self.receive_slot.is_enabled() != enabled;
        self.receive_slot.set_enabled(enabled);
        if changed {
            self.broadcast_local_state_to_paired_peers();
        }
    }

    /// Mutes or unmutes incoming PC audio playback without tearing down the receiver.
    pub fn set_playback_muted(&mut self, muted: bool) {
        let changed = self.receive_slot.is_muted() != muted;
        self.receive_slot.set_muted(muted);
        if changed {
            self.broadcast_local_state_to_paired_peers();
        }
    }

    /// Adjusts incoming PC audio playback gain (`0.0..=2.0`).
    pub fn set_playback_gain(&mut self, gain: f32) {
        self.receive_slot.set_gain(gain);
    }

    /// Resets accumulated TX/RX audio slot diagnostic counters for clean calibration runs.
    pub fn reset_diagnostics(&mut self) {
        self.ingest_slot.reset_diagnostics();
        self.receive_slot.reset_diagnostics();
    }

    /// Updates the list of local iOS microphone inputs (from `AVAudioSession.availableInputs`)
    /// and the currently selected input ID so paired PCs can inspect and switch them remotely.
    pub fn set_local_input_devices(
        &mut self,
        devices: Vec<RemoteInputDevice>,
        selected_input_id: Option<String>,
    ) {
        let changed = self.local_input_devices != devices
            || self.selected_input_device_id != selected_input_id;
        self.local_input_devices = devices;
        self.selected_input_device_id = selected_input_id;
        if changed {
            self.broadcast_local_state_to_paired_peers();
        }
    }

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
                        self.remote_video_control
                            .receiver_states
                            .remove(device_id.as_str());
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
            self.broadcast_local_state_to_paired_peers();
        }

        // 2. Drain authenticated remote-control packets from paired PCs.
        self.drain_and_handle_remote_control();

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
        control::RemoteControlPacket,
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

        let ios_addr = format!("127.0.0.1:{}", ios.service_port()).parse().unwrap();
        let video_controls = [
            (
                RemoteControlPacket::SetVideoSubscription { active: false },
                false,
                0,
            ),
            (
                RemoteControlPacket::SetVideoSubscription { active: true },
                true,
                1,
            ),
            (RemoteControlPacket::RequestKeyframe, true, 2),
        ];
        for (packet, active, expected_keyframes) in video_controls {
            pc.audio_transport
                .send_control(ios_addr, packet)
                .expect("PC video control should be queued");
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                let snapshot = ios.poll_snapshot();
                if let Some(receiver) = snapshot
                    .remote_video_control
                    .receiver_states
                    .get(&paired_pc.device_id)
                    && receiver.subscribed == active
                    && receiver.keyframe_request_seq == expected_keyframes
                {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "iOS should see the PC subscription or keyframe request"
                );
                thread::sleep(Duration::from_millis(20));
            }
        }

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

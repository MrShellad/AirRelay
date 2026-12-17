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

use gpui::Image;
use relay_core::{
    audio::{
        AudioCaptureTarget, AudioPlaybackSink, AudioTelemetryUpdate, apply_master_bus_dsp,
        compute_stereo_levels, generate_acoustic_ping_chirp,
    },
    denoise::{DenoiseMode, VoiceDenoiser},
    remote_control::RemoteDirectionArbiter,
    virtual_mic::VirtualMicSink,
};
use relay_protocol::{
    discovery::DeviceId,
    media::{
        DEFAULT_CHANNELS, DEFAULT_SAMPLE_RATE_HZ, PCM_FRAME_DURATION_MS, PCM_SAMPLES_PER_CHANNEL,
    },
};
use relay_transport::{QuinnAudioTransport, RemoteControlInbound};
use relay_windows::{NativeDriverVirtualMicSink, WasapiAudioPlayback, WasapiLoopbackCapture};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::view_model::{AudioSourceKind, ChannelMode, LatencyPingStatus, MediaUiState};

const TELEMETRY_STALE_TIMEOUT: Duration = Duration::from_millis(350);
const OUTBOUND_LIVENESS_TIMEOUT: Duration = Duration::from_millis(1000);
const INPUT_DISABLE_GRACE_TIMEOUT: Duration = Duration::from_millis(1500);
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

mod capture_mixer;
mod diagnostics_tools;
mod local_outputs;
mod outbound_routes;
mod projection;
mod remote_control;

include!("remote_mixer.rs");
include!("local_mixer.rs");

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
    outbound_peer_last_seen: HashMap<String, Instant>,
    auto_added_incoming_peers: HashSet<String>,
    input_disable_grace: HashMap<String, Instant>,
    /// Tracks outbound static-IP unicast probe timestamps keyed by peer IP for RTT measurement.
    probe_sent_at: HashMap<std::net::IpAddr, Instant>,
    /// Shared edge-triggered arbiter for inbound remote audio direction requests (`ApplyRole`).
    direction_arbiter: RemoteDirectionArbiter,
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
        let quic_tx_slots: QuicOutboundList = Arc::new(Mutex::new(Vec::new()));
        let remote_peer_mixer = Arc::new(RemotePeerMixer::new());
        let mixer_active = Arc::new(AtomicBool::new(false));
        let remote_mixer_stop = Arc::new(AtomicBool::new(false));
        let remote_mixer_worker = {
            let mixer_for_thread = Arc::clone(&remote_peer_mixer);
            let monitor_for_thread = playback.clone();
            let master_for_thread = Arc::clone(&master_sinks_slot);
            let native_vmic_for_thread = Arc::clone(&native_vmic_sink);
            let quic_tx_for_thread = Arc::clone(&quic_tx_slots);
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
                        quic_tx_for_thread,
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
            quic_tx_slots,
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
            outbound_peer_last_seen: HashMap::new(),
            auto_added_incoming_peers: HashSet::new(),
            input_disable_grace: HashMap::new(),
            probe_sent_at: HashMap::new(),
            direction_arbiter: RemoteDirectionArbiter::new(),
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
            self.auto_added_incoming_peers.remove(&id);
            self.input_disable_grace.remove(&id);
            self.direction_arbiter.forget_peer(&id);
        }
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
        entry_a.control.set(1.0, false, false, true, true, true);
        entry_b.control.set(1.0, false, false, false, true, true);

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
        let mut remote_peers: Vec<(String, Vec<f32>)> = Vec::new();
        let (any_master, any_monitor) =
            mixer.mix_all_peers_into(&mut master, &mut monitor, &mut remote_peers, &mut states);

        assert!(any_master);
        assert!(any_monitor);
        assert_eq!(remote_peers.len(), 2);
        let peer_a_remote = remote_peers
            .iter()
            .find(|(id, _)| id == "ios-phone-a")
            .map(|(_, f)| f[FRAME_SAMPLES_INTERLEAVED - 1])
            .unwrap();
        assert!((peer_a_remote - 0.25).abs() < 1e-3);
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

        use super::{AudioBridge, MediaUiState};
        use crate::view_model::{AudioSourceEntry, AudioSourceKind};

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

    #[test]
    fn output_route_toggle_does_not_request_inactive_peer_mic() {
        let mut ui = super::MediaUiState::default();
        let peer_id = "mobile-iphone-1";
        let source_id = format!("{peer_id}-mic");

        // Register paired mobile device and add its track to the mixer, while mic is NOT streaming.
        ui.audio_sources.push(crate::view_model::AudioSourceEntry {
            source_id: source_id.clone(),
            device_name: "iPhone".into(),
            source_label: "设备音频".into(),
            kind: crate::view_model::AudioSourceKind::PhoneMicrophone,
            base_level_l: 0.0,
            base_level_r: 0.0,
        });
        ui.add_audio_source_by_id(&source_id);
        assert!(ui.has_track(&source_id));

        // 1. Track is in mixer, but mobile is not streaming -> must NOT request mic open.
        assert!(
            !super::AudioBridge::should_peer_keep_sending(&ui, peer_id),
            "inactive mixer track must not cause Output Route start/pause to open mobile mic"
        );

        // 2. Once mobile is actively streaming audio to PC -> preserve mic state across playback toggles.
        ui.incoming_audio_peers.push(peer_id.to_string());
        assert!(super::AudioBridge::should_peer_keep_sending(&ui, peer_id));

        // 3. If remote snapshot explicitly reports mic_enabled = false, never re-open it.
        ui.remote_peer_states.insert(
            peer_id.to_string(),
            relay_protocol::control::PeerAudioStateSnapshot {
                device_id: peer_id.to_string(),
                sending_to_device_id: None,
                playback_enabled: true,
                playback_muted: false,
                selected_output_device_ids: Vec::new(),
                output_devices: Vec::new(),
                capturable_apps: Vec::new(),
                allow_remote_control: true,
                stream_bitrate_kbps: 128,
                mic_enabled: false,
                selected_input_device_id: None,
                input_devices: Vec::new(),
                sending_to_device_ids: Vec::new(),
                denoise_level: 0,
            },
        );
        assert!(
            !super::AudioBridge::should_peer_keep_sending(&ui, peer_id),
            "explicitly disabled remote mic must never be re-opened by Output Route toggles"
        );
    }

    #[test]
    fn disable_device_input_track_not_readded_by_inflight_telemetry() {
        use std::{
            net::{IpAddr, Ipv4Addr, SocketAddr},
            time::{Duration, Instant},
        };

        use relay_core::audio::{AudioConnectionStatus, AudioMetrics, AudioTelemetryUpdate};
        use relay_protocol::{discovery::DeviceId, media::AudioCodec};

        use super::{
            AudioBridge, INPUT_DISABLE_GRACE_TIMEOUT, MediaUiState, TELEMETRY_STALE_TIMEOUT,
        };
        use crate::view_model::{AudioSourceEntry, AudioSourceKind};

        let mut bridge = AudioBridge::start(
            0,
            DeviceId::new("pc-local").unwrap(),
            vec![DeviceId::new("peer-phone").unwrap()],
        );
        let mut ui = MediaUiState::default();
        let peer_id = "peer-phone";
        let source_id = format!("{peer_id}-mic");
        let peer_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 18899);
        ui.paired_device_ids.push(peer_id.into());
        ui.audio_sources.push(AudioSourceEntry {
            source_id: source_id.clone(),
            device_name: "Phone".into(),
            source_label: "输入轨".into(),
            kind: AudioSourceKind::PhoneMicrophone,
            base_level_l: 0.0,
            base_level_r: 0.0,
        });

        let make_incoming = || AudioTelemetryUpdate {
            peer_addr,
            peer_device_id: Some(peer_id.into()),
            is_incoming: true,
            status: AudioConnectionStatus::Connected {
                codec: AudioCodec::Opus,
            },
            level_l: 0.2,
            level_r: 0.2,
            metrics: AudioMetrics::default(),
        };

        let t0 = Instant::now();
        // 1. Incoming audio auto-adds the track once.
        bridge.apply_telemetry_updates(vec![make_incoming()], t0, &mut ui);
        assert!(ui.has_track(&source_id));

        // 2. User clicks Input Track once to remove it; in-flight packets arrive 20 ms later.
        bridge.disable_device_input_track(peer_id, Some(peer_addr), &mut ui);
        assert!(!ui.has_track(&source_id));

        bridge.apply_telemetry_updates(
            vec![make_incoming()],
            t0 + Duration::from_millis(20),
            &mut ui,
        );
        assert!(
            !ui.has_track(&source_id),
            "in-flight incoming telemetry must not re-add a just-removed input track"
        );

        // 3. After the incoming stream actually stops and the disable grace window expires,
        // a brand-new incoming stream from the same peer can auto-add again.
        let t_after_stop = t0
            + Duration::from_millis(20)
            + TELEMETRY_STALE_TIMEOUT
            + INPUT_DISABLE_GRACE_TIMEOUT
            + Duration::from_millis(50);
        bridge.apply_telemetry_updates(Vec::new(), t_after_stop, &mut ui);
        bridge.apply_telemetry_updates(
            vec![make_incoming()],
            t_after_stop + Duration::from_millis(20),
            &mut ui,
        );
        assert!(
            ui.has_track(&source_id),
            "a brand-new incoming stream after peer stops should auto-add cleanly"
        );
    }

    #[test]
    fn outbound_liveness_is_tracked_per_peer_and_requires_verified_rtt() {
        use std::{
            net::{IpAddr, Ipv4Addr, SocketAddr},
            time::{Duration, Instant},
        };

        use relay_core::audio::{AudioConnectionStatus, AudioMetrics, AudioTelemetryUpdate};
        use relay_protocol::{discovery::DeviceId, media::AudioCodec};

        use super::{AudioBridge, MediaUiState, OUTBOUND_LIVENESS_TIMEOUT};

        let mut bridge = AudioBridge::start(
            0,
            DeviceId::new("pc-local").unwrap(),
            vec![
                DeviceId::new("home-pc").unwrap(),
                DeviceId::new("offline-ipad").unwrap(),
            ],
        );
        let mut ui = MediaUiState::default();
        ui.paired_device_ids.push("home-pc".into());
        ui.paired_device_ids.push("offline-ipad".into());

        let home_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 168, 100, 210)), 8899);
        let ipad_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 168, 100, 8)), 8899);

        // Both devices are selected in Output Routes; only home-pc is actively sending.
        bridge.start_sending_to("home-pc", home_addr, &mut ui);
        bridge.start_sending_to("offline-ipad", ipad_addr, &mut ui);
        bridge.sending_targets.insert("home-pc".into(), home_addr);
        bridge
            .sending_targets
            .insert("offline-ipad".into(), ipad_addr);

        let t0 = Instant::now();
        // Unverified Connected status (latency_ms = None, e.g. plain UDP before first pong)
        // must NOT mark either peer as online.
        bridge.apply_telemetry_updates(
            vec![AudioTelemetryUpdate {
                peer_addr: ipad_addr,
                peer_device_id: None,
                is_incoming: false,
                status: AudioConnectionStatus::Connected {
                    codec: AudioCodec::Opus,
                },
                level_l: 0.0,
                level_r: 0.0,
                metrics: AudioMetrics::default(),
            }],
            t0,
            &mut ui,
        );
        assert!(!ui.is_outbound_audio_connected_to("offline-ipad"));
        assert!(!ui.is_outbound_audio_connected_to("home-pc"));

        // Verified Connected telemetry (with measured RTT) for home-pc marks ONLY home-pc.
        bridge.apply_telemetry_updates(
            vec![AudioTelemetryUpdate {
                peer_addr: home_addr,
                peer_device_id: None,
                is_incoming: false,
                status: AudioConnectionStatus::Connected {
                    codec: AudioCodec::Opus,
                },
                level_l: 0.1,
                level_r: 0.1,
                metrics: AudioMetrics {
                    latency_ms: Some(3),
                    ..AudioMetrics::default()
                },
            }],
            t0 + Duration::from_millis(50),
            &mut ui,
        );
        assert!(ui.is_outbound_audio_connected_to("home-pc"));
        assert!(
            !ui.is_outbound_audio_connected_to("offline-ipad"),
            "another peer's live outbound stream must never mark an offline peer online"
        );

        // Reconnecting clears home-pc immediately, and staleness also expires it.
        bridge.apply_telemetry_updates(
            vec![AudioTelemetryUpdate {
                peer_addr: home_addr,
                peer_device_id: None,
                is_incoming: false,
                status: AudioConnectionStatus::Reconnecting { attempt: 1 },
                level_l: 0.0,
                level_r: 0.0,
                metrics: AudioMetrics::default(),
            }],
            t0 + Duration::from_millis(100),
            &mut ui,
        );
        assert!(!ui.is_outbound_audio_connected_to("home-pc"));

        // Re-confirm then expire after OUTBOUND_LIVENESS_TIMEOUT.
        let t1 = t0 + Duration::from_millis(200);
        bridge.apply_telemetry_updates(
            vec![AudioTelemetryUpdate {
                peer_addr: home_addr,
                peer_device_id: None,
                is_incoming: false,
                status: AudioConnectionStatus::Connected {
                    codec: AudioCodec::Opus,
                },
                level_l: 0.1,
                level_r: 0.1,
                metrics: AudioMetrics {
                    latency_ms: Some(2),
                    ..AudioMetrics::default()
                },
            }],
            t1,
            &mut ui,
        );
        assert!(ui.is_outbound_audio_connected_to("home-pc"));
        bridge.apply_telemetry_updates(
            Vec::new(),
            t1 + OUTBOUND_LIVENESS_TIMEOUT + Duration::from_millis(10),
            &mut ui,
        );
        assert!(!ui.is_outbound_audio_connected_to("home-pc"));
    }
}

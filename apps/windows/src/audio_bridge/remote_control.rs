//! Reliable QUIC remote control signaling: outbound peer commands, inbound command dispatch, and local state snapshots.

use std::{net::SocketAddr, sync::atomic::Ordering, time::Instant};

use relay_core::{audio::AudioCaptureTarget, denoise::DenoiseMode};
use relay_protocol::control::{
    MetadataFrame, PeerAudioStateSnapshot, RemoteAppSource, RemoteControlPacket,
    RemoteOutputDevice, TallyState,
};
use relay_transport::RemoteControlInbound;

use crate::view_model::{MediaUiState, MixerTab};

use super::{AudioBridge, INPUT_DISABLE_GRACE_TIMEOUT};

impl AudioBridge {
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
    pub fn send_video_subscription(&self, target_addr: SocketAddr, active: bool) -> bool {
        self.transport.as_ref().is_some_and(|transport| {
            transport
                .send_control(
                    target_addr,
                    RemoteControlPacket::SetVideoSubscription { active },
                )
                .is_ok()
        })
    }

    /// Requests an immediate H.264 IDR keyframe (PLI) from the video sender over QUIC control.
    pub fn request_video_keyframe(&self, target_addr: SocketAddr) -> bool {
        self.transport.as_ref().is_some_and(|transport| {
            transport
                .send_control(target_addr, RemoteControlPacket::RequestKeyframe)
                .is_ok()
        })
    }

    /// Notifies a paired peer of the independent NDI-style input (`want_peer_send`)
    /// and output (`want_peer_play`) track states over the reliable QUIC control channel.
    pub(super) fn sync_remote_track_directions(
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

    /// Ensures a paired peer whose Input Track is already present in the local mixer
    /// has its remote audio capture activated (used when a device comes online or reconnects
    /// so mixer membership and remote capture state always stay consistent).
    pub fn ensure_device_input_capture_active(
        &mut self,
        peer_device_id: &str,
        target_addr: SocketAddr,
        ui: &MediaUiState,
    ) {
        if !ui.paired_device_ids.iter().any(|id| id == peer_device_id) {
            return;
        }
        if self
            .input_disable_grace
            .get(peer_device_id)
            .is_some_and(|deadline| Instant::now() < *deadline)
        {
            return;
        }
        let want_peer_play = self.sending_targets.contains_key(peer_device_id);
        self.sync_remote_track_directions(target_addr, true, want_peer_play);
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
        self.input_disable_grace.remove(peer_device_id);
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
        self.sync_playback_controls(ui);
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
        // Suppress immediate auto-re-add from in-flight incoming packets while the remote
        // peer processes `ApplyRole(want_peer_send = false)`. Cleared once the stream stops.
        if self.incoming_peer_last_seen.contains_key(peer_device_id) {
            self.auto_added_incoming_peers
                .insert(peer_device_id.to_string());
        }
        self.input_disable_grace.insert(
            peer_device_id.to_string(),
            Instant::now() + INPUT_DISABLE_GRACE_TIMEOUT,
        );
        self.sync_playback_controls(ui);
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

    pub(super) fn poll_and_handle_remote_control(&mut self, ui: &mut MediaUiState) -> bool {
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

                        // Edge-trigger `want_peer_send` via shared `relay-core` arbiter and NEVER
                        // echo `ApplyRole` back (`notify_peer = false`) so bidirectional PC↔PC
                        // routing never enters a control ping-pong loop or overrides local toggles.
                        let actions = self.direction_arbiter.on_apply_role(
                            &inbound.peer_device_id,
                            want_peer_send,
                            want_peer_play,
                            None,
                            false,
                        );
                        if let Some(want_send) = actions.change_send {
                            if want_send {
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
}

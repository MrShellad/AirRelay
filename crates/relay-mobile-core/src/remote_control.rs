//! Authenticated QUIC remote-control command dispatch and local state snapshot builder.
//!
//! Uses `relay_core::remote_control::RemoteDirectionArbiter` to edge-trigger independent
//! microphone (want_peer_send) and playback (want_peer_play) directions.

#![forbid(unsafe_code)]

use std::{net::SocketAddr, time::Instant};

use relay_protocol::control::{PeerAudioStateSnapshot, RemoteControlPacket, RemoteOutputDevice};
use relay_transport::RemoteControlInbound;

use crate::engine::IosAudioEngine;

impl IosAudioEngine {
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

    pub(crate) fn push_local_state_to_peer(&self, target_addr: SocketAddr) {
        let snap = self.build_local_control_snapshot();
        let _ = self
            .audio_transport
            .send_control(target_addr, RemoteControlPacket::StateSnapshot(snap));
    }

    /// Proactively pushes the mobile device's authoritative audio state snapshot to all
    /// currently reachable paired peers so PC Device Sidebar & Inspector stay in sync
    /// immediately whenever the user toggles mic, speaker, mute, bitrate, or input device.
    pub(crate) fn broadcast_local_state_to_paired_peers(&self) {
        let snap = self.build_local_control_snapshot();
        for record in self.pairing_state.paired_devices() {
            let id = record.device_id.as_str();
            let target_addr = self
                .discovered
                .get(id)
                .map(|peer| peer.address)
                .or_else(|| {
                    if self.streaming_target_device_id.as_deref() == Some(id) {
                        self.streaming_target_addr
                    } else {
                        None
                    }
                })
                .or_else(|| {
                    if self.last_control_seen.contains_key(id) {
                        record.address.parse::<SocketAddr>().ok()
                    } else {
                        None
                    }
                });
            if let Some(addr) = target_addr {
                let _ = self
                    .audio_transport
                    .send_control(addr, RemoteControlPacket::StateSnapshot(snap.clone()));
            }
        }
    }

    pub(crate) fn drain_and_handle_remote_control(&mut self) {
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
                        let actions = self.direction_arbiter.on_apply_role(
                            &inbound.peer_device_id,
                            want_peer_send,
                            want_peer_play,
                            Some(self.receive_slot.is_enabled()),
                            true,
                        );
                        if let Some(want_play) = actions.change_play {
                            self.set_playback_enabled(want_play);
                            self.remote_playback_control.playback_request_seq = self
                                .remote_playback_control
                                .playback_request_seq
                                .wrapping_add(1);
                            self.remote_playback_control.requested_playback_enabled =
                                Some(want_play);
                            self.remote_playback_control.requested_source_device_id =
                                Some(inbound.peer_device_id.clone());
                        }
                        if let Some(want_send) = actions.change_send {
                            self.remote_mic_control.mic_request_seq =
                                self.remote_mic_control.mic_request_seq.wrapping_add(1);
                            self.remote_mic_control.requested_mic_enabled = Some(want_send);
                            self.remote_mic_control.requested_target_device_id =
                                Some(inbound.peer_device_id.clone());
                        }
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
                        self.direction_arbiter
                            .record_explicit_send(&inbound.peer_device_id, enabled);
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
                        self.direction_arbiter
                            .record_explicit_play(&inbound.peer_device_id, want_play);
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
                    let receiver = self
                        .remote_video_control
                        .receiver_states
                        .entry(inbound.peer_device_id.as_str().to_owned())
                        .or_default();
                    receiver.subscribed = active;
                    if active {
                        receiver.keyframe_request_seq =
                            receiver.keyframe_request_seq.wrapping_add(1);
                    }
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
                    let receiver = self
                        .remote_video_control
                        .receiver_states
                        .entry(inbound.peer_device_id.as_str().to_owned())
                        .or_default();
                    receiver.keyframe_request_seq = receiver.keyframe_request_seq.wrapping_add(1);
                    self.remote_video_control.keyframe_request_seq = self
                        .remote_video_control
                        .keyframe_request_seq
                        .wrapping_add(1);
                }
                RemoteControlPacket::Metadata(_) | RemoteControlPacket::StateSnapshot(_) => {}
            }
        }
    }
}

//! Immutable FFI snapshot DTOs and pure status projection helpers for mobile clients.

#![forbid(unsafe_code)]

use std::collections::HashMap;

use relay_protocol::{control::TallyState, discovery::DEFAULT_SERVICE_PORT, media::AudioCodec};
use serde::{Deserialize, Serialize};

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
    pub receiver_states: HashMap<String, VideoReceiverState>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct VideoReceiverState {
    pub subscribed: bool,
    pub keyframe_request_seq: u64,
}

impl Default for VideoReceiverState {
    fn default() -> Self {
        Self {
            subscribed: true,
            keyframe_request_seq: 0,
        }
    }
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
            receiver_states: HashMap::new(),
        }
    }
}

pub(crate) fn compute_ios_peer_online(
    in_bonjour: bool,
    sending_connected: bool,
    receiving_audio: bool,
    recent_control: bool,
    is_manual: bool,
) -> bool {
    in_bonjour || sending_connected || receiving_audio || recent_control || is_manual
}

pub(crate) fn codec_label(codec: AudioCodec) -> &'static str {
    match codec {
        AudioCodec::Opus => "Opus",
        AudioCodec::PcmI16 => "PCM 16-bit",
        AudioCodec::PcmI24 => "Hi-Res PCM 24-bit",
    }
}

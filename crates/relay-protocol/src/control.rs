//! Platform-independent remote device audio role control messages.
//!
//! Enables any paired endpoint to switch another paired endpoint between
//! Standby, InputSource (remote sends audio to controller), OutputSpeaker
//! (controller sends audio to remote as a temporary speaker/virtual mic),
//! and Duplex, without touching the remote device's UI.

use serde::{Deserialize, Serialize};

/// Maximum encoded size of a single remote control JSON packet (64 KiB).
pub const MAX_CONTROL_PACKET_BYTES: usize = 65_536;

/// High-level audio role of a paired remote device from the controller's perspective.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum PeerAudioRole {
    /// Connected/paired, no active audio flow in either direction.
    #[default]
    Standby,
    /// Remote device captures & streams audio into the controller's mixer.
    InputSource,
    /// Controller streams audio to the remote device for playback (temporary speaker / vmic).
    OutputSpeaker,
    /// Simultaneous bidirectional audio between controller and remote device.
    Duplex,
}

impl PeerAudioRole {
    pub const ALL: [Self; 4] = [
        Self::Standby,
        Self::InputSource,
        Self::OutputSpeaker,
        Self::Duplex,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Standby => "待机",
            Self::InputSource => "作为输入",
            Self::OutputSpeaker => "作为输出",
            Self::Duplex => "双向",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::Standby => "保持连接，当前不传输音频",
            Self::InputSource => "接收该设备声音并汇入本机混音台",
            Self::OutputSpeaker => "将本机混音推向该设备播放（临时喇叭 / 虚拟麦）",
            Self::Duplex => "同时接收该设备声音并向其播放本机混音",
        }
    }

    pub const fn from_directions(peer_sending_to_me: bool, me_sending_to_peer: bool) -> Self {
        match (peer_sending_to_me, me_sending_to_peer) {
            (false, false) => Self::Standby,
            (true, false) => Self::InputSource,
            (false, true) => Self::OutputSpeaker,
            (true, true) => Self::Duplex,
        }
    }

    pub const fn wants_peer_send(self) -> bool {
        matches!(self, Self::InputSource | Self::Duplex)
    }

    pub const fn wants_peer_play(self) -> bool {
        matches!(self, Self::OutputSpeaker | Self::Duplex)
    }
}

/// Summary of an audio render/playback endpoint available on a remote peer.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RemoteOutputDevice {
    pub id: String,
    pub name: String,
    pub is_virtual: bool,
    pub is_default: bool,
}

/// Summary of a microphone / audio input endpoint available on a remote peer
/// (e.g. built-in iPhone/iPad mic, AirPods, USB-C mic).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RemoteInputDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// Summary of a whitelisted capturable application on a remote peer.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RemoteAppSource {
    pub process_name: String,
    pub display_name: String,
    pub category: String,
    pub active: bool,
}

/// Authoritative audio state reported by a remote peer to a paired controller.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct PeerAudioStateSnapshot {
    pub device_id: String,
    /// Device ID that this peer is currently streaming audio to, if any.
    pub sending_to_device_id: Option<String>,
    /// Whether this peer's local playback/master output is currently enabled.
    pub playback_enabled: bool,
    /// Whether this peer's local master playback is muted.
    pub playback_muted: bool,
    /// Currently active playback device IDs on this peer.
    pub selected_output_device_ids: Vec<String>,
    /// Available playback endpoints on this peer (speakers, headphones, virtual mics).
    pub output_devices: Vec<RemoteOutputDevice>,
    /// Whitelisted capturable applications running on this peer.
    pub capturable_apps: Vec<RemoteAppSource>,
    /// Whether this peer allows paired controllers to change its audio state.
    pub allow_remote_control: bool,
    /// Current outbound audio streaming bitrate in kbps (`0` = lossless PCM, `64/128/192/320` = Opus, `2304` = Hi-Res 24-bit PCM).
    #[serde(default = "default_stream_bitrate_kbps")]
    pub stream_bitrate_kbps: u16,
    /// Whether this peer's local microphone capture is currently active.
    #[serde(default)]
    pub mic_enabled: bool,
    /// Currently selected microphone / audio input endpoint ID on this peer, if any.
    #[serde(default)]
    pub selected_input_device_id: Option<String>,
    /// Available microphone / audio input endpoints on this peer.
    #[serde(default)]
    pub input_devices: Vec<RemoteInputDevice>,
    /// All device IDs this peer is currently streaming audio to (multi-target fan-out).
    #[serde(default)]
    pub sending_to_device_ids: Vec<String>,
}

fn default_stream_bitrate_kbps() -> u16 {
    128
}

/// Control packets exchanged over authenticated QUIC bidirectional streams.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RemoteControlPacket {
    /// Requests the peer's latest `PeerAudioStateSnapshot`.
    QueryState { requester_listen_port: u16 },
    /// Requests the peer to switch its send/play state relative to the requester.
    ApplyRole {
        requester_listen_port: u16,
        want_peer_send: bool,
        want_peer_play: bool,
    },
    /// Selects a single playback endpoint on the remote peer (`None` disables playback outputs).
    SetOutputDevice {
        requester_listen_port: u16,
        device_id: Option<String>,
    },
    /// Mutes or unmutes local playback on the remote peer.
    SetPlaybackMuted {
        requester_listen_port: u16,
        muted: bool,
    },
    /// Toggles capture of a whitelisted application on the remote peer.
    ToggleCaptureApp {
        requester_listen_port: u16,
        process_name: String,
    },
    /// Updates the remote peer's outbound audio streaming quality (`0` = lossless PCM, else Opus kbps).
    SetStreamBitrate {
        requester_listen_port: u16,
        bitrate_kbps: u16,
    },
    /// Enables or disables microphone capture & outbound streaming on the remote peer.
    SetMicEnabled {
        requester_listen_port: u16,
        enabled: bool,
    },
    /// Selects a specific microphone / audio input device on the remote peer (`None` = system default).
    SetInputDevice {
        requester_listen_port: u16,
        device_id: Option<String>,
    },
    /// Remotely configures the mobile peer's camera ISP & hardware H.264 encoder parameters.
    SetVideoConfig {
        requester_listen_port: u16,
        config: RemoteVideoConfig,
    },
    /// Authoritative state snapshot sent back by the peer.
    StateSnapshot(PeerAudioStateSnapshot),
}

/// Mobile-side camera capture & hardware H.264 encoder settings pushed from PC remote control.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct RemoteVideoConfig {
    /// Target video width (`720` / `1280` / `1920`, `0` = keep current).
    #[serde(default)]
    pub width: u16,
    /// Target video height (`720` / `1080`, `0` = keep current).
    #[serde(default)]
    pub height: u16,
    /// Target frame rate (`30` / `60`, `0` = keep current).
    #[serde(default)]
    pub fps: u16,
    /// Target hardware encoder average bitrate in kbps (`0` = auto by resolution/fps).
    #[serde(default)]
    pub bitrate_kbps: u16,
    /// Optional lens index (`0` = main wide, `1` = ultra-wide, `2` = telephoto, `3` = front).
    #[serde(default)]
    pub lens_index: Option<u8>,
    /// Optional horizontal mirror toggle applied in the mobile capture pipeline.
    #[serde(default)]
    pub mirrored: Option<bool>,
    /// Optional hardware ISP zoom factor in tenths (`10` = 1.0x, `20` = 2.0x).
    #[serde(default)]
    pub zoom_tenths: Option<u16>,
    /// Optional hardware video stabilization toggle.
    #[serde(default)]
    pub stabilization: Option<bool>,
}

#[cfg(test)]
mod tests {
    use super::PeerAudioRole;

    #[test]
    fn peer_audio_role_maps_directions_consistently() {
        assert_eq!(
            PeerAudioRole::from_directions(false, false),
            PeerAudioRole::Standby
        );
        assert_eq!(
            PeerAudioRole::from_directions(true, false),
            PeerAudioRole::InputSource
        );
        assert_eq!(
            PeerAudioRole::from_directions(false, true),
            PeerAudioRole::OutputSpeaker
        );
        assert_eq!(
            PeerAudioRole::from_directions(true, true),
            PeerAudioRole::Duplex
        );
        assert!(PeerAudioRole::OutputSpeaker.wants_peer_play());
        assert!(!PeerAudioRole::OutputSpeaker.wants_peer_send());
        assert!(PeerAudioRole::InputSource.wants_peer_send());
        assert!(!PeerAudioRole::InputSource.wants_peer_play());
    }
}

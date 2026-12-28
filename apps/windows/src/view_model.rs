//! UI state model for the multi-device source pool, OBS-style audio mixer,
//! virtual microphone master bus, and context-sensitive inspector.
//!
//! Strictly decoupled from `relay-core` and GPUI rendering widgets.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use relay_core::{
    audio::{AudioCaptureTarget, AudioConnectionStatus, AudioOutputDeviceEntry, AudioProcessEntry},
    video::VideoTelemetry,
};
use relay_protocol::{
    control::{
        CameraTelemetryMetadata, DeviceHealthMetadata, MetadataFrame, MetadataPayload,
        PeerAudioStateSnapshot, TallyState,
    },
    discovery::DeviceKind,
};

use crate::theme::{AppThemePreset, InstalledFontOption, layout};

/// Default preset fader volume percentage (`0..=150`) restored on double-click.
/// Reserved as the fallback value until user-configurable presets are added in Settings.
pub const DEFAULT_PRESET_VOLUME_GAIN: u8 = 100;

/// Responsive layout breakpoint derived from viewport logical width.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LayoutBreakpoint {
    Compact,
    Medium,
    Wide,
}

impl LayoutBreakpoint {
    pub fn from_width(width_dp: f32) -> Self {
        if width_dp < layout::BREAKPOINT_COMPACT {
            Self::Compact
        } else if width_dp < layout::BREAKPOINT_WIDE {
            Self::Medium
        } else {
            Self::Wide
        }
    }
}

/// AI neural voice denoise level per audio track.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DenoiseLevel {
    Off,
    Standard,
    Strong,
}

impl DenoiseLevel {
    pub const ALL: [Self; 3] = [Self::Off, Self::Standard, Self::Strong];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "关闭",
            Self::Standard => "标准",
            Self::Strong => "强效",
        }
    }

    pub const fn as_u8(self) -> u8 {
        match self {
            Self::Off => 0,
            Self::Standard => 1,
            Self::Strong => 2,
        }
    }

    pub const fn from_u8(raw: u8) -> Self {
        match raw {
            1 => Self::Standard,
            2 => Self::Strong,
            _ => Self::Off,
        }
    }
}

/// Independent toggle routing flags for a mixer track (can enable either, both, or neither).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AudioRouteTarget {
    pub virtual_mic: bool,
    pub phone_output: bool,
}

impl AudioRouteTarget {
    #[allow(dead_code)]
    pub const VIRTUAL_MIC: Self = Self {
        virtual_mic: true,
        phone_output: false,
    };

    pub const BOTH: Self = Self {
        virtual_mic: true,
        phone_output: true,
    };

    pub fn toggle_virtual_mic(&mut self) {
        self.virtual_mic = !self.virtual_mic;
    }

    pub fn toggle_phone_output(&mut self) {
        self.phone_output = !self.phone_output;
    }

    pub const fn label(self) -> &'static str {
        match (self.virtual_mic, self.phone_output) {
            (true, true) => "本地 + 远端",
            (true, false) => "本地",
            (false, true) => "远端",
            (false, false) => "未路由",
        }
    }

    pub const fn feeds_virtual_mic(self) -> bool {
        self.virtual_mic
    }

    pub const fn feeds_phone_output(self) -> bool {
        self.phone_output
    }
}

/// Channel mapping for a mixer track.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChannelMode {
    Stereo,
    MonoSum,
}

impl ChannelMode {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Stereo => "立体声",
            Self::MonoSum => "单声道合并",
        }
    }
}

/// Active tab at the top of the central audio mixer.
/// Active tab in the left sidebar segmented control.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SidebarTab {
    #[default]
    Devices,
    AppSources,
}

/// Active tab in the central mixer panel.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MixerTab {
    #[default]
    Devices,
    Apps,
}

/// Origin kind of an audio source in the left source pool.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioSourceKind {
    PhoneMicrophone,
    DesktopLoopback,
}

/// An available audio source exposed by a connected device or local Windows host.
#[derive(Clone, Debug)]
pub struct AudioSourceEntry {
    pub source_id: String,
    pub device_name: String,
    pub source_label: String,
    pub kind: AudioSourceKind,
    pub base_level_l: f32,
    pub base_level_r: f32,
}

/// One active channel strip inside the central OBS-style audio mixer.
#[derive(Clone, Debug)]
pub struct MixerTrack {
    pub source_id: String,
    pub device_name: String,
    pub source_label: String,
    pub kind: AudioSourceKind,
    pub gain: u8,
    pub muted: bool,
    pub solo: bool,
    pub monitoring: bool,
    pub route: AudioRouteTarget,
    pub denoise: DenoiseLevel,
    pub channel_mode: ChannelMode,
    pub base_level_l: f32,
    pub base_level_r: f32,
}

impl MixerTrack {
    pub fn from_source(source: &AudioSourceEntry) -> Self {
        let default_route = match source.kind {
            AudioSourceKind::PhoneMicrophone => AudioRouteTarget::BOTH,
            AudioSourceKind::DesktopLoopback => AudioRouteTarget::BOTH,
        };
        let default_denoise = match source.kind {
            AudioSourceKind::PhoneMicrophone | AudioSourceKind::DesktopLoopback => {
                DenoiseLevel::Off
            }
        };
        Self {
            source_id: source.source_id.clone(),
            device_name: source.device_name.clone(),
            source_label: source.source_label.clone(),
            kind: source.kind,
            gain: DEFAULT_PRESET_VOLUME_GAIN,
            muted: false,
            solo: false,
            monitoring: false,
            route: default_route,
            denoise: default_denoise,
            channel_mode: ChannelMode::Stereo,
            base_level_l: source.base_level_l,
            base_level_r: source.base_level_r,
        }
    }
}

/// Master output bus feeding the Windows Virtual Microphone and local output sinks.
#[derive(Clone, Debug)]
pub struct MasterBusState {
    pub gain: u8,
    pub muted: bool,
    /// Master gate for local playback & virtual microphone outputs (does not alter selected routes).
    pub local_enabled: bool,
    /// Master gate for remote paired-device streaming outputs (does not alter selected routes).
    pub remote_enabled: bool,
    pub limiter_enabled: bool,
    pub sample_rate_khz: u16,
    pub stream_bitrate_kbps: u16,
    pub output_buffer_ms: u16,
    pub sync_offset_ms: i16,
}

impl Default for MasterBusState {
    fn default() -> Self {
        Self {
            gain: DEFAULT_PRESET_VOLUME_GAIN,
            muted: false,
            local_enabled: true,
            remote_enabled: false,
            limiter_enabled: true,
            sample_rate_khz: 48,
            stream_bitrate_kbps: 128,
            output_buffer_ms: 20,
            sync_offset_ms: 0,
        }
    }
}

/// A discovered LAN device candidate shown inside the "添加设备" popover.
#[derive(Clone, Debug)]
pub struct DiscoveredDevice {
    pub id: String,
    pub name: String,
    pub device_kind: DeviceKind,
    pub transport_badge: String,
    pub address: String,
    pub latency_ms: Option<u32>,
    pub compatible: bool,
    pub has_camera: bool,
}

/// Active first-time Bluetooth-style 6-digit numeric comparison pairing prompt.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActivePairingView {
    pub device_name: String,
    pub grouped_code: String,
    pub waiting_for_peer: bool,
}

/// Right-click context menu anchored to a device card in the left source pool.
#[derive(Clone, Debug)]
pub struct DeviceContextMenuState {
    pub device_id: String,
    pub device_name: String,
    pub pos_x: f32,
    pub pos_y: f32,
}

/// Secondary confirmation prompt before removing and unpairing a device.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PendingRemoveDevice {
    pub device_id: String,
    pub device_name: String,
}

/// Modal state for assigning a custom display name (alias) to a paired device.
/// User-facing refined device form-factor icon (`PC / Mac / 手机 / Pad`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DeviceIconKind {
    #[default]
    Pc,
    Mac,
    Phone,
    Pad,
}

impl DeviceIconKind {
    pub const ALL: [Self; 4] = [Self::Pc, Self::Mac, Self::Phone, Self::Pad];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Pc => "PC",
            Self::Mac => "Mac",
            Self::Phone => "手机",
            Self::Pad => "Pad",
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pc => "pc",
            Self::Mac => "mac",
            Self::Phone => "phone",
            Self::Pad => "pad",
        }
    }

    pub fn from_str_opt(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "pc" => Some(Self::Pc),
            "mac" => Some(Self::Mac),
            "phone" => Some(Self::Phone),
            "pad" => Some(Self::Pad),
            _ => None,
        }
    }

    /// Infers the default refined device icon from its platform kind and display name.
    pub fn infer(kind: relay_protocol::discovery::DeviceKind, name: &str) -> Self {
        let lower = name.to_ascii_lowercase();
        if lower.contains("ipad") || lower.contains("pad") || lower.contains("tablet") {
            return Self::Pad;
        }
        match kind {
            relay_protocol::discovery::DeviceKind::MacOs => Self::Mac,
            relay_protocol::discovery::DeviceKind::AppleIos
            | relay_protocol::discovery::DeviceKind::AndroidPhone => Self::Phone,
            relay_protocol::discovery::DeviceKind::WindowsDesktop
            | relay_protocol::discovery::DeviceKind::LinuxDesktop
            | relay_protocol::discovery::DeviceKind::Unknown => Self::Pc,
        }
    }
}

/// Modal state for assigning a custom display alias and icon to a paired device.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PendingRenameDevice {
    pub device_id: String,
    pub original_name: String,
    pub draft_name: String,
    pub icon_kind: DeviceIconKind,
}

/// Section tab inside the desktop Settings modal.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SettingsTab {
    #[default]
    General,
    Appearance,
    AudioVideo,
    Streaming,
    Network,
}

impl SettingsTab {
    pub const ALL: [Self; 5] = [
        Self::General,
        Self::Appearance,
        Self::AudioVideo,
        Self::Streaming,
        Self::Network,
    ];
}

/// Distribution-channel feature flag: keep native SysVAD driver code wired underneath,
/// while hiding the native driver switcher in UI until EV/WHQL driver signing is complete.
pub const SHOW_NATIVE_VMIC_UI: bool = false;
/// Official VB-Audio Virtual Cable download page opened by the onboarding guide.
pub const VBCABLE_DOWNLOAD_URL: &str = "https://vb-audio.com/Cable/";

/// Top-level tab of the right sidebar separating track/video settings, local output routing,
/// and minimal remote-device audio role control.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum InspectorPanelTab {
    #[default]
    TrackSettings,
    Output,
    RemoteDevice,
}

/// Filter category for the Output Routes panel beside the mixer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum OutputRoutesFilter {
    #[default]
    Selected,
    VirtualMic,
    LocalAudio,
    PairedDevices,
}

/// Dockable Picture-in-Picture (PiP) placement for the temporary floating video preview:
/// center, 4 corners, or vertical/horizontal edges (mapped 1-to-1 onto a 3x3 spatial grid).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum VideoPipPosition {
    TopLeft,
    DockTop,
    TopRight,
    DockLeft,
    Center,
    DockRight,
    BottomLeft,
    DockBottom,
    #[default]
    BottomRight,
}

impl VideoPipPosition {
    pub const GRID_3X3: [[Self; 3]; 3] = [
        [Self::TopLeft, Self::DockTop, Self::TopRight],
        [Self::DockLeft, Self::Center, Self::DockRight],
        [Self::BottomLeft, Self::DockBottom, Self::BottomRight],
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TopLeft => "top-left",
            Self::DockTop => "dock-top",
            Self::TopRight => "top-right",
            Self::DockLeft => "dock-left",
            Self::Center => "center",
            Self::DockRight => "dock-right",
            Self::BottomLeft => "bottom-left",
            Self::DockBottom => "dock-bottom",
            Self::BottomRight => "bottom-right",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "top-left" => Self::TopLeft,
            "dock-top" => Self::DockTop,
            "top-right" => Self::TopRight,
            "dock-left" => Self::DockLeft,
            "center" => Self::Center,
            "dock-right" => Self::DockRight,
            "bottom-left" => Self::BottomLeft,
            "dock-bottom" => Self::DockBottom,
            _ => Self::BottomRight,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::TopLeft => "左上角",
            Self::DockTop => "顶部横栏",
            Self::TopRight => "右上角",
            Self::DockLeft => "左侧竖栏",
            Self::Center => "居中预览",
            Self::DockRight => "右侧竖栏",
            Self::BottomLeft => "左下角",
            Self::DockBottom => "底部横栏",
            Self::BottomRight => "右下角",
        }
    }
}

/// Aggregated latest low-frequency metadata received from a paired peer over the unified channel.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PeerMetadataSnapshot {
    pub health: Option<DeviceHealthMetadata>,
    pub camera: Option<CameraTelemetryMetadata>,
    pub custom: HashMap<String, Vec<(String, String)>>,
    pub last_timestamp_us: u64,
}

impl PeerMetadataSnapshot {
    pub fn apply(&mut self, frame: MetadataFrame) {
        self.last_timestamp_us = frame.timestamp_us;
        match frame.payload {
            MetadataPayload::DeviceHealth(health) => self.health = Some(health),
            MetadataPayload::CameraTelemetry(cam) => self.camera = Some(cam),
            MetadataPayload::Custom { namespace, entries } => {
                self.custom.insert(namespace, entries);
            }
        }
    }
}

/// Drives the context-sensitive right inspector.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum InspectorTarget {
    Track(String),
    VideoStage,
    MasterBus,
}

/// NDI-style real-time On Air / Preview status of the current desktop device,
/// reflecting actual local mixing, outbound streaming, virtual camera video, and remote tally.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LocalOnAirStatus {
    /// Actively mixing live audio into enabled local output(s) or virtual microphone.
    pub mixing: bool,
    /// Actively streaming audio outbound to connected remote peer(s) (or confirmed by remote tally).
    pub streaming: bool,
    /// Actively outputting live incoming video to the Virtual Camera.
    pub video: bool,
    /// Local monitor-only audio or non-VCam video preview when not ON AIR.
    pub local_preview: bool,
    /// Remote receiver/mixer reported PREVIEW tally for this PC's stream when not ON AIR.
    pub remote_preview: bool,
}

impl LocalOnAirStatus {
    pub const fn is_on_air(self) -> bool {
        self.mixing || self.streaming || self.video
    }

    pub const fn is_preview(self) -> bool {
        !self.is_on_air() && (self.local_preview || self.remote_preview)
    }

    pub const fn is_active(self) -> bool {
        self.is_on_air() || self.is_preview()
    }
}

pub const LENS_OPTIONS: [&str; 4] = [
    "后置主摄 (24mm f/1.78)",
    "后置超广角 (13mm f/2.2)",
    "后置长焦 (77mm 3x 光学)",
    "前置原深感镜头 (自拍模式)",
];

pub const RESOLUTION_OPTIONS: [(&str, &str); 3] = [
    ("720P", "1280×720 (720P)"),
    ("1080P", "1920×1080 (1080P)"),
    ("4K", "3840×2160 (4K UHD)"),
];

pub const FPS_OPTIONS: [(&str, &str); 2] = [("30FPS", "30 FPS (省电)"), ("60FPS", "60 FPS (丝滑)")];

pub const CODEC_OPTIONS: [(&str, &str); 3] = [
    ("NVENC · HEVC", "H.265 (HEVC) · NVIDIA NVENC 硬件加速"),
    ("NVENC · H.264", "H.264 (AVC) · 极致兼容性"),
    ("AV1 · LowLatency", "AV1 · 超低延迟实验模式"),
];

pub const SYNC_OFFSETS_MS: [i16; 4] = [0, 20, 40, -20];
pub const OUTPUT_BUFFER_OPTIONS_MS: [(u16, &str); 3] =
    [(10, "10 ms"), (20, "20 ms"), (40, "40 ms")];
pub const AUDIO_BITRATE_OPTIONS_KBPS: [(u16, &str, &str); 5] = [
    (64, "64k", "省流"),
    (128, "128k", "标准"),
    (192, "192k", "高清"),
    (320, "320k", "极致"),
    (0, "无损", "PCM"),
];
pub const UI_SCALE_OPTIONS_PCT: [(u16, &str); 5] = [
    (90, "90%"),
    (100, "100%"),
    (115, "115%"),
    (125, "125%"),
    (140, "140%"),
];

/// Live status of the built-in acoustic Pulse Ping end-to-end latency calibration.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum LatencyPingStatus {
    #[default]
    Idle,
    Running,
    Measured {
        latency_ms: f32,
        confidence: f32,
    },
    Failed(String),
}

/// Lock-free real-time pipeline counters for isolating capture vs mixer vs playback issues.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AudioPipelineDebug {
    pub capture_frames: u64,
    pub capture_discontinuities: u64,
    pub capture_dropped: u64,
    pub mixer_frames_out: u64,
    pub playback_ring_fill_ms: u32,
    pub playback_underrun_samples: u64,
    pub playback_rebuffer_count: u64,
    pub playback_overflow_count: u64,
    pub remote_mix_fill_ms: u32,
    pub remote_mix_underruns: u64,
    pub remote_mix_trims: u64,
    pub remote_mix_overflows: u64,
    pub tx_clipped_samples: u64,
    pub rx_clipped_samples: u64,
    pub decode_errors: u64,
    pub plc_frames: u64,
    pub out_of_order_drops: u64,
}

/// Baseline snapshot of cumulative diagnostic counters captured on user reset,
/// and also returned as the effective delta values for display & JSON export.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DiagnosticsCounters {
    pub packets_sent: u64,
    pub packets_received: u64,
    pub packets_dropped: u64,
    pub capture_frames: u64,
    pub capture_discontinuities: u64,
    pub capture_dropped: u64,
    pub mixer_frames_out: u64,
    pub playback_underrun_samples: u64,
    pub playback_rebuffer_count: u64,
    pub playback_overflow_count: u64,
    pub remote_mix_underruns: u64,
    pub remote_mix_trims: u64,
    pub remote_mix_overflows: u64,
    pub tx_clipped_samples: u64,
    pub rx_clipped_samples: u64,
    pub decode_errors: u64,
    pub plc_frames: u64,
    pub out_of_order_drops: u64,
    pub video_frames_dropped: u64,
    pub video_queue_dropped: u64,
    pub video_decode_errors: u64,
}

impl DiagnosticsCounters {
    #[inline]
    fn delta(raw: u64, baseline: u64) -> u64 {
        if raw >= baseline { raw - baseline } else { raw }
    }
}

/// Local interactive UI state for the multi-device hub & mixer workspace.
/// Isolated real-time network & audio telemetry for a single paired device so concurrent
/// multi-device streams never overwrite or flicker each other's metrics.
#[derive(Clone, Debug, Default)]
pub struct PeerStreamTelemetry {
    pub latency_ms: Option<u32>,
    pub latency_history_ms: VecDeque<u32>,
    pub bitrate_bps: Option<u64>,
    pub packet_loss_ratio: Option<f32>,
    pub buffer_depth_ms: Option<u32>,
    pub packets_sent: u64,
    pub packets_received: u64,
    pub packets_dropped: u64,
    pub last_updated: Option<Instant>,
}

impl PeerStreamTelemetry {
    pub fn push_latency_sample(&mut self, ms: u32) {
        const MAX_SAMPLES: usize = 36;
        if self.latency_history_ms.len() >= MAX_SAMPLES {
            self.latency_history_ms.pop_front();
        }
        self.latency_history_ms.push_back(ms);
    }

    #[allow(dead_code)]
    pub fn latency_stats(&self) -> Option<(u32, u32)> {
        if self.latency_history_ms.is_empty() {
            return None;
        }
        let sum: u64 = self.latency_history_ms.iter().map(|&v| u64::from(v)).sum();
        let avg = (sum / self.latency_history_ms.len() as u64) as u32;
        let max = self.latency_history_ms.iter().copied().max().unwrap_or(0);
        Some((avg, max))
    }

    pub fn bitrate_text(&self) -> String {
        match self.bitrate_bps {
            Some(bps) if bps >= 1_000_000 => format!("{:.2} Mbps", bps as f64 / 1_000_000.0),
            Some(bps) if bps > 0 => format!("{} kbps", bps / 1_000),
            _ => "—".into(),
        }
    }

    pub fn packet_loss_text(&self) -> String {
        match self.packet_loss_ratio {
            Some(ratio) => format!("{:.1}%", ratio * 100.0),
            None => "—".into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct MediaUiState {
    pub vcam_enabled: bool,
    pub vmic_enabled: bool,
    pub rotation_deg: u16,
    pub flip_h: bool,
    pub flip_v: bool,
    pub show_grid: bool,
    pub brightness: u16,
    pub contrast: u16,
    pub zoom_tenths: u16,
    pub lens_index: usize,
    pub resolution_index: usize,
    pub fps_index: usize,
    pub codec_index: usize,
    pub is_pinned: bool,
    pub show_add_device_popover: bool,
    /// Pre-filtered LAN peers eligible to be added/paired (excludes self and already-added devices).
    pub discovered_devices: Vec<DiscoveredDevice>,
    /// True when LAN discovery sees peers, but all of them have already been added locally.
    pub all_discovered_already_added: bool,
    pub local_ip_text: Option<String>,
    pub local_port: u16,
    pub discovery_error: Option<String>,
    pub active_pairing: Option<ActivePairingView>,
    pub pairing_notice: Option<String>,
    pub paired_device_ids: Vec<String>,
    pub device_context_menu: Option<DeviceContextMenuState>,
    pub active_device_properties_id: Option<String>,
    pub pending_remove_device: Option<PendingRemoveDevice>,
    pub pending_rename_device: Option<PendingRenameDevice>,
    pub device_icon_overrides: HashMap<String, DeviceIconKind>,
    /// Paired devices currently receiving outbound audio from this PC (supports multi-device fan-out).
    pub audio_streaming_target_ids: Vec<String>,
    /// Paired devices with confirmed live outbound audio connectivity (RTT/pong verified per peer).
    pub connected_outbound_audio_peers: Vec<String>,
    pub incoming_audio_peers: Vec<String>,
    pub allow_remote_control: bool,
    pub encrypted_transport: bool,
    pub force_controller_denoise: bool,
    pub virtual_mic_backend: relay_core::virtual_mic::VirtualMicBackendKind,
    pub virtual_mic_status: relay_core::virtual_mic::VirtualMicStatusSnapshot,
    pub vbcable_guide_dismissed: bool,
    pub show_vbcable_guide_modal: bool,
    pub vbcable_probe_completed: bool,
    pub remote_peer_states: HashMap<String, PeerAudioStateSnapshot>,
    pub remote_control_notice: Option<String>,
    /// NDI-inspired tally feedback pushed by a remote receiver/mixer to this desktop endpoint.
    pub inbound_tally: TallyState,
    /// Last unicast control/probe response instant per paired device ID (used for static IP liveness).
    pub peer_last_pong: HashMap<String, Instant>,
    /// Measured unicast control probe RTT (ms) per paired device ID when mDNS is unavailable.
    pub peer_probe_rtt_ms: HashMap<String, u32>,
    /// Aggregated unified metadata channel snapshots per paired device ID (battery, thermal, camera).
    pub peer_metadata: HashMap<String, PeerMetadataSnapshot>,
    pub audio_connection_status: AudioConnectionStatus,
    pub audio_error: Option<String>,
    pub selected_capture_apps: Vec<AudioCaptureTarget>,
    pub capturable_apps: Vec<AudioProcessEntry>,
    pub output_devices: Vec<AudioOutputDeviceEntry>,
    pub master_output_device_ids: Vec<String>,
    /// Subset of `master_output_device_ids` currently enabled (open WASAPI render sink).
    pub enabled_local_output_device_ids: HashSet<String>,
    /// Subset of `audio_streaming_target_ids` currently enabled for remote output.
    pub enabled_remote_output_device_ids: HashSet<String>,
    pub show_capture_source_popover: bool,
    pub capture_drawer_progress: f32,
    pub live_latency_ms: Option<u32>,
    pub latency_history_ms: VecDeque<u32>,
    pub live_bitrate_bps: Option<u64>,
    pub live_packet_loss_ratio: Option<f32>,
    pub live_buffer_depth_ms: Option<u32>,
    pub live_packets_sent: u64,
    pub live_packets_received: u64,
    pub live_packets_dropped: u64,
    /// Per-device isolated stream telemetry keyed by `device_id`.
    pub peer_stream_telemetry: HashMap<String, PeerStreamTelemetry>,
    pub show_video_stage: bool,
    pub video_presentation_mode: relay_core::video::VideoPresentationMode,
    pub cast_scale_mode: relay_core::video::CastScaleMode,
    pub video_pip_position: VideoPipPosition,
    pub show_pip_position_picker: bool,
    pub output_routes_filter: OutputRoutesFilter,
    pub show_diagnostics_popover: bool,
    pub show_settings_modal: bool,
    pub active_settings_tab: SettingsTab,
    pub theme_preset: AppThemePreset,
    pub language_choice: crate::localization::LanguageChoice,
    pub language: crate::localization::Language,
    /// Empty string means system default (`Segoe UI`).
    pub font_family: String,
    /// Lazily populated only when the user opens Settings (never scanned at startup).
    pub available_fonts: Option<Vec<InstalledFontOption>>,
    pub ui_scale_pct: u16,
    pub launch_at_startup: bool,
    pub close_to_tray: bool,
    pub custom_device_name: String,
    pub preferred_service_port: u16,
    pub port_draft_input: String,
    pub settings_notice: Option<String>,
    pub diagnostics_export_notice: Option<String>,
    pub diagnostics_baseline: DiagnosticsCounters,
    pub pipeline_debug: AudioPipelineDebug,
    pub video_telemetry: VideoTelemetry,
    pub vcam_status: relay_core::virtual_cam::VirtualCameraStatusSnapshot,
    pub video_listen_port: u16,
    pub video_decoder_adapter: String,
    pub available_video_adapters: Option<Vec<relay_core::video::VideoAdapterInfo>>,
    pub latency_ping_status: LatencyPingStatus,
    pub test_tone_active: bool,
    pub show_add_track_popover: bool,
    pub is_scanning: bool,
    pub scan_angle_rad: f32,
    pub wave_phase: f32,
    pub show_camera_drawer: bool,
    pub open_select_id: Option<String>,
    pub rendered_select_id: Option<String>,
    pub select_open_progress: f32,
    pub manual_address: String,
    pub manual_address_error: Option<String>,
    pub focused_input_id: Option<String>,
    pub audio_sources: Vec<AudioSourceEntry>,
    pub mixer_tracks: Vec<MixerTrack>,
    pub active_sidebar_tab: SidebarTab,
    pub active_mixer_tab: MixerTab,
    pub default_preset_gain: u8,
    pub master_bus: MasterBusState,
    pub inspector_panel_tab: InspectorPanelTab,
    pub inspector_target: InspectorTarget,
}

impl Default for MediaUiState {
    fn default() -> Self {
        Self {
            vcam_enabled: true,
            vmic_enabled: true,
            rotation_deg: 0,
            flip_h: false,
            flip_v: false,
            show_grid: true,
            brightness: 100,
            contrast: 100,
            zoom_tenths: 10,
            lens_index: 0,
            resolution_index: 1,
            fps_index: 1,
            codec_index: 0,
            is_pinned: false,
            show_add_device_popover: false,
            discovered_devices: Vec::new(),
            all_discovered_already_added: false,
            local_ip_text: None,
            local_port: relay_protocol::discovery::DEFAULT_SERVICE_PORT,
            discovery_error: None,
            active_pairing: None,
            pairing_notice: None,
            paired_device_ids: Vec::new(),
            device_context_menu: None,
            active_device_properties_id: None,
            pending_remove_device: None,
            pending_rename_device: None,
            device_icon_overrides: HashMap::new(),
            audio_streaming_target_ids: Vec::new(),
            connected_outbound_audio_peers: Vec::new(),
            incoming_audio_peers: Vec::new(),
            allow_remote_control: true,
            encrypted_transport: false,
            force_controller_denoise: false,
            virtual_mic_backend: relay_core::virtual_mic::VirtualMicBackendKind::Auto,
            virtual_mic_status: relay_core::virtual_mic::VirtualMicStatusSnapshot::default(),
            vbcable_guide_dismissed: false,
            show_vbcable_guide_modal: false,
            vbcable_probe_completed: false,
            remote_peer_states: HashMap::new(),
            remote_control_notice: None,
            inbound_tally: TallyState::default(),
            peer_last_pong: HashMap::new(),
            peer_probe_rtt_ms: HashMap::new(),
            peer_metadata: HashMap::new(),
            audio_connection_status: AudioConnectionStatus::Idle,
            audio_error: None,
            selected_capture_apps: Vec::new(),
            capturable_apps: Vec::new(),
            output_devices: Vec::new(),
            master_output_device_ids: Vec::new(),
            enabled_local_output_device_ids: HashSet::new(),
            enabled_remote_output_device_ids: HashSet::new(),
            show_capture_source_popover: false,
            capture_drawer_progress: 0.0,
            live_latency_ms: None,
            latency_history_ms: VecDeque::with_capacity(40),
            live_bitrate_bps: None,
            live_packet_loss_ratio: None,
            live_buffer_depth_ms: None,
            live_packets_sent: 0,
            live_packets_received: 0,
            live_packets_dropped: 0,
            peer_stream_telemetry: HashMap::new(),
            show_video_stage: true,
            video_presentation_mode: relay_core::video::VideoPresentationMode::Pip,
            cast_scale_mode: relay_core::video::CastScaleMode::Fit,
            show_diagnostics_popover: false,
            show_settings_modal: false,
            active_settings_tab: SettingsTab::General,
            theme_preset: AppThemePreset::ObsidianDark,
            language_choice: crate::localization::LanguageChoice::SimplifiedChinese,
            language: crate::localization::Language::SimplifiedChinese,
            font_family: String::new(),
            available_fonts: None,
            ui_scale_pct: 115,
            launch_at_startup: false,
            close_to_tray: true,
            custom_device_name: String::new(),
            preferred_service_port: relay_protocol::discovery::DEFAULT_SERVICE_PORT,
            port_draft_input: relay_protocol::discovery::DEFAULT_SERVICE_PORT.to_string(),
            settings_notice: None,
            diagnostics_export_notice: None,
            diagnostics_baseline: DiagnosticsCounters::default(),
            pipeline_debug: AudioPipelineDebug::default(),
            video_telemetry: VideoTelemetry::default(),
            vcam_status: relay_core::virtual_cam::VirtualCameraStatusSnapshot::default(),
            video_listen_port: relay_protocol::video::video_port_for(
                relay_protocol::discovery::DEFAULT_SERVICE_PORT,
            ),
            video_decoder_adapter: "auto".into(),
            available_video_adapters: None,
            latency_ping_status: LatencyPingStatus::Idle,
            test_tone_active: false,
            show_add_track_popover: false,
            is_scanning: false,
            scan_angle_rad: 0.0,
            wave_phase: 0.0,
            show_camera_drawer: false,
            open_select_id: None,
            rendered_select_id: None,
            select_open_progress: 0.0,
            manual_address: String::new(),
            manual_address_error: None,
            focused_input_id: None,
            audio_sources: Vec::new(),
            mixer_tracks: Vec::new(),
            active_sidebar_tab: SidebarTab::Devices,
            active_mixer_tab: MixerTab::Devices,
            default_preset_gain: DEFAULT_PRESET_VOLUME_GAIN,
            master_bus: MasterBusState::default(),
            inspector_panel_tab: InspectorPanelTab::TrackSettings,
            inspector_target: InspectorTarget::MasterBus,
            video_pip_position: VideoPipPosition::BottomRight,
            show_pip_position_picker: false,
            output_routes_filter: OutputRoutesFilter::Selected,
        }
    }
}

impl MediaUiState {
    pub fn select_progress(&self, select_id: &str) -> f32 {
        if self.rendered_select_id.as_deref() == Some(select_id) {
            self.select_open_progress.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    pub fn close_select_immediate(&mut self) {
        self.open_select_id = None;
        self.rendered_select_id = None;
        self.select_open_progress = 0.0;
    }

    #[allow(
        dead_code,
        reason = "synchronous helper for tests and immediate toggles"
    )]
    pub fn toggle_select(&mut self, select_id: &str) {
        if self.open_select_id.as_deref() == Some(select_id) {
            self.close_select_immediate();
        } else {
            self.open_select_id = Some(select_id.to_string());
            self.rendered_select_id = Some(select_id.to_string());
            self.select_open_progress = 1.0;
        }
    }

    pub fn validate_manual_address(&mut self) -> bool {
        let trimmed = crate::localization::normalize_network_digits(&self.manual_address);
        let valid = trimmed.parse::<std::net::SocketAddr>().is_ok()
            || trimmed.parse::<std::net::IpAddr>().is_ok()
            || (trimmed.contains(':') && !trimmed.starts_with(':') && !trimmed.ends_with(':'));
        if trimmed.is_empty() || !valid {
            self.manual_address_error = Some(
                self.language
                    .text(crate::localization::Message::InvalidManualAddress)
                    .into(),
            );
            false
        } else {
            self.manual_address = trimmed;
            self.manual_address_error = None;
            true
        }
    }

    pub fn reset_video_adjustments(&mut self) {
        self.rotation_deg = 0;
        self.flip_h = false;
        self.flip_v = false;
        self.brightness = 100;
        self.contrast = 100;
        self.zoom_tenths = 10;
    }

    pub fn has_track(&self, source_id: &str) -> bool {
        self.mixer_tracks.iter().any(|t| t.source_id == source_id)
    }

    pub fn add_audio_source_by_id(&mut self, source_id: &str) {
        if self.has_track(source_id) {
            self.inspector_target = InspectorTarget::Track(source_id.to_string());
            return;
        }
        if let Some(source) = self
            .audio_sources
            .iter()
            .find(|src| src.source_id == source_id)
            .cloned()
        {
            self.mixer_tracks.push(MixerTrack::from_source(&source));
            self.inspector_target = InspectorTarget::Track(source.source_id);
        }
    }

    /// Adds a known audio source to the mixer without stealing current inspector focus.
    pub fn ensure_audio_source_track_silent(&mut self, source_id: &str) -> bool {
        if self.has_track(source_id) {
            return false;
        }
        if let Some(source) = self
            .audio_sources
            .iter()
            .find(|src| src.source_id == source_id)
            .cloned()
        {
            self.mixer_tracks.push(MixerTrack::from_source(&source));
            true
        } else {
            false
        }
    }

    pub fn remove_audio_track(&mut self, source_id: &str) {
        self.mixer_tracks.retain(|t| t.source_id != source_id);
        if matches!(&self.inspector_target, InspectorTarget::Track(id) if id == source_id) {
            self.inspector_target = self
                .mixer_tracks
                .first()
                .map(|t| InspectorTarget::Track(t.source_id.clone()))
                .unwrap_or(InspectorTarget::MasterBus);
        }
    }

    /// Reorders a mixer track within its own `AudioSourceKind` group (Devices or Software)
    /// by `delta` (`-1` moves earlier/left, `+1` moves later/right).
    pub fn move_track_order(&mut self, source_id: &str, delta: isize) -> bool {
        if delta == 0 {
            return false;
        }
        let Some(kind) = self
            .mixer_tracks
            .iter()
            .find(|t| t.source_id == source_id)
            .map(|t| t.kind)
        else {
            return false;
        };
        let same_kind_indices: Vec<usize> = self
            .mixer_tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.kind == kind)
            .map(|(idx, _)| idx)
            .collect();
        let Some(pos) = same_kind_indices
            .iter()
            .position(|&idx| self.mixer_tracks[idx].source_id == source_id)
        else {
            return false;
        };
        let target_pos = pos as isize + delta;
        if target_pos < 0 || target_pos >= same_kind_indices.len() as isize {
            return false;
        }
        let from_idx = same_kind_indices[pos];
        let to_idx = same_kind_indices[target_pos as usize];
        self.mixer_tracks.swap(from_idx, to_idx);
        true
    }

    pub fn remove_audio_source(&mut self, source_id: &str) {
        self.audio_sources.retain(|s| s.source_id != source_id);
        self.remove_audio_track(source_id);
    }

    pub fn rename_audio_source_device(&mut self, source_id: &str, new_device_name: &str) {
        if let Some(src) = self
            .audio_sources
            .iter_mut()
            .find(|s| s.source_id == source_id)
        {
            src.device_name = new_device_name.to_string();
        }
        if let Some(track) = self
            .mixer_tracks
            .iter_mut()
            .find(|t| t.source_id == source_id)
        {
            track.device_name = new_device_name.to_string();
        }
    }

    pub fn track_mut(&mut self, source_id: &str) -> Option<&mut MixerTrack> {
        self.mixer_tracks
            .iter_mut()
            .find(|t| t.source_id == source_id)
    }

    pub fn track(&self, source_id: &str) -> Option<&MixerTrack> {
        self.mixer_tracks.iter().find(|t| t.source_id == source_id)
    }

    /// Resets a mixer track's fader volume to the configured default preset gain (`0..=150`).
    pub fn reset_track_gain(&mut self, source_id: &str) {
        let preset = self.default_preset_gain.min(150);
        if let Some(track) = self.track_mut(source_id) {
            track.gain = preset;
        }
    }

    /// Resets the master bus fader volume to the configured default preset gain (`0..=150`).
    pub fn reset_master_gain(&mut self) {
        self.master_bus.gain = self.default_preset_gain.min(150);
    }

    /// Returns `true` if a paired peer responded to a unicast control probe within `ttl`.
    pub fn is_peer_probe_alive(&self, device_id: &str, ttl: Duration) -> bool {
        self.peer_last_pong
            .get(device_id)
            .is_some_and(|last| last.elapsed() <= ttl)
    }

    pub fn is_receiving_audio_from(&self, device_id: &str) -> bool {
        self.incoming_audio_peers.iter().any(|id| id == device_id)
    }

    pub fn is_local_output_enabled(&self, device_id: &str) -> bool {
        self.enabled_local_output_device_ids.contains(device_id)
    }

    pub fn is_remote_output_enabled(&self, device_id: &str) -> bool {
        self.enabled_remote_output_device_ids.contains(device_id)
    }

    pub fn is_streaming_to(&self, device_id: &str) -> bool {
        self.audio_streaming_target_ids
            .iter()
            .any(|id| id == device_id)
    }

    pub fn is_outbound_audio_connected_to(&self, device_id: &str) -> bool {
        self.connected_outbound_audio_peers
            .iter()
            .any(|id| id == device_id)
    }

    /// Computes this desktop device's real-time NDI-style On Air / Preview status
    /// strictly from live media activity, active routing, master bus gates, and remote tally.
    pub fn local_on_air_status(&self) -> LocalOnAirStatus {
        let any_solo = self.any_solo();
        let master_unmuted = !self.master_bus.muted;

        let track_has_live_source = |track: &MixerTrack| match track.kind {
            AudioSourceKind::PhoneMicrophone => {
                let peer_id = track
                    .source_id
                    .strip_suffix("-mic")
                    .unwrap_or(&track.source_id);
                self.is_receiving_audio_from(peer_id)
            }
            AudioSourceKind::DesktopLoopback => {
                self.selected_capture_apps
                    .iter()
                    .any(|target| match target {
                        AudioCaptureTarget::Application { pid, .. } => {
                            track.source_id == format!("app-{pid}")
                        }
                        AudioCaptureTarget::SystemExcludingSelf => track.source_id == "system",
                    })
            }
        };
        let track_is_unmuted =
            |track: &MixerTrack| !track.muted && track.gain > 0 && (!any_solo || track.solo);

        let has_local_sink = !self.enabled_local_output_device_ids.is_empty()
            || (self.virtual_mic_status.active_backend
                == relay_core::virtual_mic::VirtualMicBackendKind::NativeDriver
                && self.virtual_mic_status.state.is_ready());
        let has_active_local_source = self.test_tone_active
            || self.mixer_tracks.iter().any(|t| {
                track_has_live_source(t) && track_is_unmuted(t) && t.route.feeds_virtual_mic()
            });
        let mixing = self.vmic_enabled
            && self.master_bus.local_enabled
            && master_unmuted
            && has_local_sink
            && has_active_local_source;

        let has_active_remote_source = self.test_tone_active
            || self.mixer_tracks.iter().any(|t| {
                t.kind == AudioSourceKind::DesktopLoopback
                    && track_has_live_source(t)
                    && track_is_unmuted(t)
                    && t.route.feeds_phone_output()
            });
        let streaming = (self.master_bus.remote_enabled
            && master_unmuted
            && !self.connected_outbound_audio_peers.is_empty()
            && has_active_remote_source)
            || self.inbound_tally.on_program;

        let video = self.video_telemetry.active && self.vcam_enabled && self.show_video_stage;

        let monitoring_audio = master_unmuted
            && self
                .mixer_tracks
                .iter()
                .any(|t| track_has_live_source(t) && !t.muted && t.gain > 0 && t.monitoring);
        let previewing_video =
            self.video_telemetry.active && self.show_video_stage && !self.vcam_enabled;

        LocalOnAirStatus {
            mixing,
            streaming,
            video,
            local_preview: monitoring_audio || previewing_video,
            remote_preview: self.inbound_tally.on_preview,
        }
    }

    pub fn any_solo(&self) -> bool {
        self.mixer_tracks.iter().any(|t| t.solo)
    }

    /// Returns `true` when the captured application track for `pid` currently has audible signal.
    pub fn is_app_pid_playing(&self, pid: u32) -> bool {
        let source_id = format!("app-{pid}");
        self.track(&source_id).is_some_and(|track| {
            let (l, r) = self.effective_track_levels(track);
            l.max(r) > 0.008
        })
    }

    /// Returns `true` if any captured application audio track currently has audible signal.
    pub fn any_app_source_playing(&self) -> bool {
        self.mixer_tracks.iter().any(|track| {
            track.kind == AudioSourceKind::DesktopLoopback && {
                let (l, r) = self.effective_track_levels(track);
                l.max(r) > 0.008
            }
        })
    }

    pub fn effective_track_levels(&self, track: &MixerTrack) -> (f32, f32) {
        let blocked_by_solo = self.any_solo() && !track.solo;
        if track.muted || blocked_by_solo {
            return (0.0, 0.0);
        }
        let scale = f32::from(track.gain) / 100.0;
        let l = (track.base_level_l * scale).clamp(0.0, 1.0);
        let r = (track.base_level_r * scale).clamp(0.0, 1.0);
        match track.channel_mode {
            ChannelMode::Stereo => (l, r),
            ChannelMode::MonoSum => {
                let mono = (l + r) * 0.5;
                (mono, mono)
            }
        }
    }

    pub fn master_levels(&self) -> (f32, f32) {
        let local_active = self.vmic_enabled && self.master_bus.local_enabled;
        let remote_active = self.master_bus.remote_enabled;
        if self.master_bus.muted || (!local_active && !remote_active) {
            return (0.0, 0.0);
        }
        let mut sum_l = 0.0f32;
        let mut sum_r = 0.0f32;
        for track in &self.mixer_tracks {
            let feeds_any = (local_active && track.route.feeds_virtual_mic())
                || (remote_active && track.route.feeds_phone_output());
            if !feeds_any {
                continue;
            }
            let (l, r) = self.effective_track_levels(track);
            sum_l += l;
            sum_r += r;
        }
        let master_scale = f32::from(self.master_bus.gain) / 100.0;
        let ceiling = if self.master_bus.limiter_enabled {
            0.92
        } else {
            1.0
        };
        (
            (sum_l * master_scale).clamp(0.0, ceiling),
            (sum_r * master_scale).clamp(0.0, ceiling),
        )
    }

    pub fn active_virtual_mic_track_count(&self) -> usize {
        let solo_active = self.any_solo();
        self.mixer_tracks
            .iter()
            .filter(|t| t.route.feeds_virtual_mic() && !t.muted && (!solo_active || t.solo))
            .count()
    }

    /// Nudges a track's gain by `delta` percentage points (clamped `0..=150`).
    pub fn nudge_track_gain(&mut self, source_id: &str, delta: i16) {
        if let Some(track) = self.track_mut(source_id) {
            let next = (i16::from(track.gain) + delta).clamp(0, 150) as u8;
            track.gain = next;
            if next > 0 && delta > 0 {
                track.muted = false;
            }
        }
    }

    /// Nudges the master bus gain by `delta` percentage points (clamped `0..=150`).
    pub fn nudge_master_gain(&mut self, delta: i16) {
        let next = (i16::from(self.master_bus.gain) + delta).clamp(0, 150) as u8;
        self.master_bus.gain = next;
        if next > 0 && delta > 0 {
            self.master_bus.muted = false;
        }
    }

    pub fn resolution_label(&self) -> &'static str {
        RESOLUTION_OPTIONS[self.resolution_index % RESOLUTION_OPTIONS.len()].1
    }

    pub fn fps_label(&self) -> &'static str {
        FPS_OPTIONS[self.fps_index % FPS_OPTIONS.len()].1
    }

    pub fn codec_label(&self) -> &'static str {
        CODEC_OPTIONS[self.codec_index % CODEC_OPTIONS.len()].1
    }

    pub fn lens_label(&self) -> &'static str {
        LENS_OPTIONS[self.lens_index % LENS_OPTIONS.len()]
    }

    pub fn zoom_text(&self) -> String {
        format!("{:.1}x", f32::from(self.zoom_tenths) / 10.0)
    }

    pub fn live_latency_text(&self) -> String {
        match self.live_latency_ms {
            Some(ms) => format!("{ms} ms"),
            None => "—".into(),
        }
    }

    pub fn is_app_capture_selected(&self, pid: u32) -> bool {
        self.selected_capture_apps.iter().any(
            |target| matches!(target, AudioCaptureTarget::Application { pid: p, .. } if *p == pid),
        )
    }

    pub fn is_device_paired(&self, device_id: &str) -> bool {
        self.paired_device_ids.iter().any(|id| id == device_id)
    }

    pub fn local_address_text(&self) -> Option<String> {
        self.local_ip_text
            .as_ref()
            .map(|ip| format!("{ip}:{}", self.local_port))
    }

    pub fn push_latency_sample(&mut self, ms: u32) {
        const MAX_SAMPLES: usize = 40;
        if self.latency_history_ms.len() >= MAX_SAMPLES {
            self.latency_history_ms.pop_front();
        }
        self.latency_history_ms.push_back(ms);
    }

    /// Returns `(avg_ms, max_ms)` over the rolling latency history window.
    #[allow(dead_code)]
    pub fn latency_stats(&self) -> Option<(u32, u32)> {
        if self.latency_history_ms.is_empty() {
            return None;
        }
        let mut sum: u64 = 0;
        let mut max_v: u32 = 0;
        for &v in &self.latency_history_ms {
            sum += u64::from(v);
            max_v = max_v.max(v);
        }
        let avg = (sum / self.latency_history_ms.len() as u64) as u32;
        Some((avg, max_v))
    }

    pub fn live_bitrate_text(&self) -> String {
        match self.live_bitrate_bps {
            Some(bps) if bps >= 1_000_000 => format!("{:.2} Mbps", bps as f64 / 1_000_000.0),
            Some(bps) if bps > 0 => format!("{} kbps", bps / 1_000),
            _ => "—".into(),
        }
    }

    pub fn live_packet_loss_text(&self) -> String {
        match self.live_packet_loss_ratio {
            Some(ratio) => format!("{:.1}%", ratio * 100.0),
            None => "—".into(),
        }
    }

    /// Resolves the effective `DeviceIconKind` for a device, honoring user overrides first
    /// and falling back to automatic platform + name inference.
    pub fn resolved_device_icon(
        &self,
        device_id: &str,
        kind: relay_protocol::discovery::DeviceKind,
        name: &str,
    ) -> DeviceIconKind {
        self.device_icon_overrides
            .get(device_id)
            .copied()
            .unwrap_or_else(|| DeviceIconKind::infer(kind, name))
    }

    /// Captures current cumulative diagnostic counters as the new zero baseline
    /// without mutating or locking any real-time audio/video threads.
    pub fn reset_diagnostics_counters(&mut self) {
        self.diagnostics_baseline = DiagnosticsCounters {
            packets_sent: self.live_packets_sent,
            packets_received: self.live_packets_received,
            packets_dropped: self.live_packets_dropped,
            capture_frames: self.pipeline_debug.capture_frames,
            capture_discontinuities: self.pipeline_debug.capture_discontinuities,
            capture_dropped: self.pipeline_debug.capture_dropped,
            mixer_frames_out: self.pipeline_debug.mixer_frames_out,
            playback_underrun_samples: self.pipeline_debug.playback_underrun_samples,
            playback_rebuffer_count: self.pipeline_debug.playback_rebuffer_count,
            playback_overflow_count: self.pipeline_debug.playback_overflow_count,
            remote_mix_underruns: self.pipeline_debug.remote_mix_underruns,
            remote_mix_trims: self.pipeline_debug.remote_mix_trims,
            remote_mix_overflows: self.pipeline_debug.remote_mix_overflows,
            tx_clipped_samples: self.pipeline_debug.tx_clipped_samples,
            rx_clipped_samples: self.pipeline_debug.rx_clipped_samples,
            decode_errors: self.pipeline_debug.decode_errors,
            plc_frames: self.pipeline_debug.plc_frames,
            out_of_order_drops: self.pipeline_debug.out_of_order_drops,
            video_frames_dropped: self.video_telemetry.frames_dropped,
            video_queue_dropped: self.video_telemetry.queue_dropped,
            video_decode_errors: self.video_telemetry.decode_errors,
        };
        if !matches!(self.latency_ping_status, LatencyPingStatus::Running) {
            self.latency_ping_status = LatencyPingStatus::Idle;
        }
        self.diagnostics_export_notice = Some(
            self.language
                .text(crate::localization::Message::DiagnosticsResetNotice)
                .into(),
        );
    }

    /// Returns effective cumulative counters relative to the last user reset.
    /// Automatically falls back to the raw value if an underlying bridge restarted.
    pub fn effective_diagnostics_counters(&self) -> DiagnosticsCounters {
        let b = &self.diagnostics_baseline;
        let p = &self.pipeline_debug;
        let v = &self.video_telemetry;
        DiagnosticsCounters {
            packets_sent: DiagnosticsCounters::delta(self.live_packets_sent, b.packets_sent),
            packets_received: DiagnosticsCounters::delta(
                self.live_packets_received,
                b.packets_received,
            ),
            packets_dropped: DiagnosticsCounters::delta(
                self.live_packets_dropped,
                b.packets_dropped,
            ),
            capture_frames: DiagnosticsCounters::delta(p.capture_frames, b.capture_frames),
            capture_discontinuities: DiagnosticsCounters::delta(
                p.capture_discontinuities,
                b.capture_discontinuities,
            ),
            capture_dropped: DiagnosticsCounters::delta(p.capture_dropped, b.capture_dropped),
            mixer_frames_out: DiagnosticsCounters::delta(p.mixer_frames_out, b.mixer_frames_out),
            playback_underrun_samples: DiagnosticsCounters::delta(
                p.playback_underrun_samples,
                b.playback_underrun_samples,
            ),
            playback_rebuffer_count: DiagnosticsCounters::delta(
                p.playback_rebuffer_count,
                b.playback_rebuffer_count,
            ),
            playback_overflow_count: DiagnosticsCounters::delta(
                p.playback_overflow_count,
                b.playback_overflow_count,
            ),
            remote_mix_underruns: DiagnosticsCounters::delta(
                p.remote_mix_underruns,
                b.remote_mix_underruns,
            ),
            remote_mix_trims: DiagnosticsCounters::delta(p.remote_mix_trims, b.remote_mix_trims),
            remote_mix_overflows: DiagnosticsCounters::delta(
                p.remote_mix_overflows,
                b.remote_mix_overflows,
            ),
            tx_clipped_samples: DiagnosticsCounters::delta(
                p.tx_clipped_samples,
                b.tx_clipped_samples,
            ),
            rx_clipped_samples: DiagnosticsCounters::delta(
                p.rx_clipped_samples,
                b.rx_clipped_samples,
            ),
            decode_errors: DiagnosticsCounters::delta(p.decode_errors, b.decode_errors),
            plc_frames: DiagnosticsCounters::delta(p.plc_frames, b.plc_frames),
            out_of_order_drops: DiagnosticsCounters::delta(
                p.out_of_order_drops,
                b.out_of_order_drops,
            ),
            video_frames_dropped: DiagnosticsCounters::delta(
                v.frames_dropped,
                b.video_frames_dropped,
            ),
            video_queue_dropped: DiagnosticsCounters::delta(v.queue_dropped, b.video_queue_dropped),
            video_decode_errors: DiagnosticsCounters::delta(v.decode_errors, b.video_decode_errors),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AudioSourceEntry, AudioSourceKind, InspectorTarget, LayoutBreakpoint, MediaUiState,
    };

    fn sample_source(source_id: &str, device_name: &str) -> AudioSourceEntry {
        AudioSourceEntry {
            source_id: source_id.into(),
            device_name: device_name.into(),
            source_label: "手机麦克风".into(),
            kind: AudioSourceKind::PhoneMicrophone,
            base_level_l: 0.4,
            base_level_r: 0.4,
        }
    }

    #[test]
    fn breakpoints_match_window_widths() {
        assert_eq!(
            LayoutBreakpoint::from_width(1000.0),
            LayoutBreakpoint::Compact
        );
        assert_eq!(
            LayoutBreakpoint::from_width(1240.0),
            LayoutBreakpoint::Medium
        );
        assert_eq!(LayoutBreakpoint::from_width(1580.0), LayoutBreakpoint::Wide);
    }

    #[test]
    fn starts_with_no_hardcoded_sources_or_tracks() {
        let state = MediaUiState::default();
        assert!(state.audio_sources.is_empty());
        assert!(state.mixer_tracks.is_empty());
        assert!(state.discovered_devices.is_empty());
        assert_eq!(state.inspector_target, InspectorTarget::MasterBus);
    }

    #[test]
    fn adding_and_removing_sources_updates_mixer_and_inspector() {
        let mut state = MediaUiState::default();
        state
            .audio_sources
            .push(sample_source("dev-a-mic", "Device A"));
        state
            .audio_sources
            .push(sample_source("dev-b-mic", "Device B"));

        state.add_audio_source_by_id("dev-a-mic");
        assert_eq!(state.mixer_tracks.len(), 1);
        assert!(!state.has_track("dev-b-mic"));

        state.add_audio_source_by_id("dev-b-mic");
        assert_eq!(state.mixer_tracks.len(), 2);
        assert_eq!(
            state.inspector_target,
            InspectorTarget::Track("dev-b-mic".into())
        );

        state.remove_audio_track("dev-b-mic");
        assert_eq!(state.mixer_tracks.len(), 1);
        assert_eq!(
            state.inspector_target,
            InspectorTarget::Track("dev-a-mic".into())
        );
    }

    #[test]
    fn solo_isolates_selected_track_and_master_mute_silences_bus() {
        let mut state = MediaUiState::default();
        state
            .audio_sources
            .push(sample_source("dev-a-mic", "Device A"));
        state
            .audio_sources
            .push(sample_source("dev-b-mic", "Device B"));
        state.add_audio_source_by_id("dev-a-mic");
        state.add_audio_source_by_id("dev-b-mic");
        assert_eq!(state.active_virtual_mic_track_count(), 2);

        if let Some(track) = state.track_mut("dev-b-mic") {
            track.solo = true;
        }
        assert_eq!(state.active_virtual_mic_track_count(), 1);
        let dev_a = state.track("dev-a-mic").unwrap();
        assert_eq!(state.effective_track_levels(dev_a), (0.0, 0.0));

        state.master_bus.muted = true;
        assert_eq!(state.master_levels(), (0.0, 0.0));
    }

    #[test]
    fn double_click_reset_restores_default_preset_gain() {
        let mut state = MediaUiState::default();
        state.audio_sources.push(sample_source("app-42", "Spotify"));
        state.add_audio_source_by_id("app-42");

        if let Some(track) = state.track_mut("app-42") {
            track.gain = 142;
        }
        state.master_bus.gain = 35;

        state.reset_track_gain("app-42");
        state.reset_master_gain();

        assert_eq!(state.track("app-42").unwrap().gain, 100);
        assert_eq!(state.master_bus.gain, 100);
    }

    #[test]
    fn reset_diagnostics_counters_tracks_deltas_and_handles_stream_restart() {
        let mut state = MediaUiState {
            live_packets_received: 41_477,
            ..Default::default()
        };
        state.pipeline_debug.remote_mix_underruns = 4;
        state.pipeline_debug.remote_mix_trims = 1;
        state.video_telemetry.decode_errors = 7;

        state.reset_diagnostics_counters();
        let zeroed = state.effective_diagnostics_counters();
        assert_eq!(zeroed.packets_received, 0);
        assert_eq!(zeroed.remote_mix_underruns, 0);
        assert_eq!(zeroed.remote_mix_trims, 0);
        assert_eq!(zeroed.video_decode_errors, 0);

        // Subsequent increments report exact post-reset deltas.
        state.live_packets_received = 41_500;
        state.pipeline_debug.remote_mix_underruns = 6;
        let delta = state.effective_diagnostics_counters();
        assert_eq!(delta.packets_received, 23);
        assert_eq!(delta.remote_mix_underruns, 2);

        // If a stream restarts and raw counters reset below the baseline, show raw directly.
        state.live_packets_received = 12;
        assert_eq!(state.effective_diagnostics_counters().packets_received, 12);
    }

    #[test]
    fn local_on_air_status_reflects_real_mixing_streaming_and_combined_states() {
        use relay_core::audio::AudioCaptureTarget;

        use crate::localization::Language;

        let mut state = MediaUiState::default();
        assert!(!state.local_on_air_status().is_active());
        assert_eq!(
            Language::SimplifiedChinese.format_on_air_badge(state.local_on_air_status()),
            None
        );

        // Idle track in mixer (not actually receiving audio) must NOT trigger ON AIR.
        state
            .audio_sources
            .push(sample_source("phone-1-mic", "iPhone"));
        state.add_audio_source_by_id("phone-1-mic");
        state
            .enabled_local_output_device_ids
            .insert("vb-cable-in".into());
        assert!(!state.local_on_air_status().is_active());

        // Live incoming audio routed to enabled local output -> ON AIR · 混音中
        state.incoming_audio_peers.push("phone-1".into());
        let mixing_only = state.local_on_air_status();
        assert!(mixing_only.mixing && !mixing_only.streaming);
        assert_eq!(
            Language::SimplifiedChinese.format_on_air_badge(mixing_only),
            Some("ON AIR · 混音中".into())
        );

        // Add captured app + live outbound streaming -> ON AIR · 混音+推流中
        state
            .selected_capture_apps
            .push(AudioCaptureTarget::Application {
                pid: 42,
                app_name: "Spotify".into(),
            });
        state.audio_sources.push(AudioSourceEntry {
            source_id: "app-42".into(),
            device_name: "Spotify".into(),
            source_label: "应用音源".into(),
            kind: AudioSourceKind::DesktopLoopback,
            base_level_l: 0.0,
            base_level_r: 0.0,
        });
        state.add_audio_source_by_id("app-42");
        state.master_bus.remote_enabled = true;
        state.connected_outbound_audio_peers.push("home-pc".into());

        let combined = state.local_on_air_status();
        assert!(combined.mixing && combined.streaming);
        assert_eq!(
            Language::SimplifiedChinese.format_on_air_badge(combined),
            Some("ON AIR · 混音+推流中".into())
        );
        assert_eq!(
            Language::English.format_on_air_badge(combined),
            Some("ON AIR · Mixing + Streaming".into())
        );

        // Disable local master gate -> only streaming remains: ON AIR · 推流中
        state.master_bus.local_enabled = false;
        let streaming_only = state.local_on_air_status();
        assert!(!streaming_only.mixing && streaming_only.streaming);
        assert_eq!(
            Language::SimplifiedChinese.format_on_air_badge(streaming_only),
            Some("ON AIR · 推流中".into())
        );

        // Master mute silences both mixing & streaming.
        state.master_bus.muted = true;
        assert!(!state.local_on_air_status().is_active());
    }

    #[test]
    fn move_track_order_swaps_within_same_kind_and_respects_bounds() {
        let mut state = MediaUiState::default();
        for (id, kind) in [
            ("dev-a-mic", AudioSourceKind::PhoneMicrophone),
            ("app-1", AudioSourceKind::DesktopLoopback),
            ("dev-b-mic", AudioSourceKind::PhoneMicrophone),
            ("dev-c-mic", AudioSourceKind::PhoneMicrophone),
        ] {
            state.audio_sources.push(AudioSourceEntry {
                source_id: id.into(),
                device_name: id.into(),
                source_label: "src".into(),
                kind,
                base_level_l: 0.0,
                base_level_r: 0.0,
            });
            state.add_audio_source_by_id(id);
        }

        // Cannot move first device earlier.
        assert!(!state.move_track_order("dev-a-mic", -1));
        // Move dev-a-mic right (skips interleaved app-1 and swaps with dev-b-mic).
        assert!(state.move_track_order("dev-a-mic", 1));
        let dev_order: Vec<&str> = state
            .mixer_tracks
            .iter()
            .filter(|t| t.kind == AudioSourceKind::PhoneMicrophone)
            .map(|t| t.source_id.as_str())
            .collect();
        assert_eq!(dev_order, vec!["dev-b-mic", "dev-a-mic", "dev-c-mic"]);

        // Move dev-c-mic left twice to the front.
        assert!(state.move_track_order("dev-c-mic", -1));
        assert!(state.move_track_order("dev-c-mic", -1));
        assert!(!state.move_track_order("dev-c-mic", -1));
        let dev_order: Vec<&str> = state
            .mixer_tracks
            .iter()
            .filter(|t| t.kind == AudioSourceKind::PhoneMicrophone)
            .map(|t| t.source_id.as_str())
            .collect();
        assert_eq!(dev_order, vec!["dev-c-mic", "dev-b-mic", "dev-a-mic"]);
    }
}

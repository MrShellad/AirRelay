package com.airrelay.android.core

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

@Serializable
data class MobileCoreConfigPayload(
    @SerialName("device_name") val deviceName: String,
    @SerialName("storage_path") val storagePath: String,
    @SerialName("preferred_port") val preferredPort: Int = 8899,
    @SerialName("transport_hint") val transportHint: String = "wifi",
    @SerialName("encrypted_transport") val encryptedTransport: Boolean = false
)

@Serializable
data class RemoteInputDevicePayload(
    val id: String,
    val name: String,
    @SerialName("is_default") val isDefault: Boolean
)

@Serializable
data class DiscoveredPeer(
    @SerialName("device_id") val deviceId: String,
    @SerialName("device_name") val deviceName: String,
    @SerialName("device_kind") val deviceKind: String = "unknown",
    val address: String,
    @SerialName("transport_badge") val transportBadge: String = "Wi-Fi",
    @SerialName("protocol_version") val protocolVersion: String = "1.0",
    @SerialName("app_version") val appVersion: String? = null,
    val compatible: Boolean = true,
    @SerialName("is_paired") val isPaired: Boolean = false,
    @SerialName("can_receive_audio") val canReceiveAudio: Boolean = true
) {
    val resolvedKind: PeerDeviceKind get() = PeerDeviceKind.fromWire(deviceKind)
}

@Serializable
data class PairedDevice(
    @SerialName("device_id") val deviceId: String,
    @SerialName("display_name") val displayName: String,
    @SerialName("device_kind") val deviceKind: String = "unknown",
    val address: String,
    @SerialName("transport_badge") val transportBadge: String = "Wi-Fi",
    @SerialName("protocol_version") val protocolVersion: String? = null,
    @SerialName("app_version") val appVersion: String? = null,
    val compatible: Boolean = true,
    val online: Boolean = false,
    @SerialName("is_streaming_target") val isStreamingTarget: Boolean = false
) {
    val resolvedKind: PeerDeviceKind get() = PeerDeviceKind.fromWire(deviceKind)
}

@Serializable
data class ActivePairing(
    @SerialName("pairing_id") val pairingId: ULong,
    @SerialName("peer_device_id") val peerDeviceId: String,
    @SerialName("peer_name") val peerName: String,
    @SerialName("peer_device_kind") val peerDeviceKind: String = "unknown",
    @SerialName("peer_address") val peerAddress: String,
    @SerialName("code_grouped") val codeGrouped: String,
    @SerialName("local_confirmed") val localConfirmed: Boolean = false,
    @SerialName("remote_confirmed") val remoteConfirmed: Boolean = false,
    @SerialName("remaining_seconds") val remainingSeconds: ULong = 0uL
)

@Serializable
data class StreamingStatus(
    val active: Boolean = false,
    @SerialName("target_device_id") val targetDeviceId: String? = null,
    @SerialName("target_device_name") val targetDeviceName: String? = null,
    @SerialName("target_address") val targetAddress: String? = null,
    val status: String = "idle",
    val codec: String? = null,
    @SerialName("encrypted_transport") val encryptedTransport: Boolean = false,
    @SerialName("test_tone_enabled") val testToneEnabled: Boolean = false,
    @SerialName("bitrate_kbps") val bitrateKbps: Int = 128,
    @SerialName("level_l") val levelL: Float = 0f,
    @SerialName("level_r") val levelR: Float = 0f,
    @SerialName("latency_ms") val latencyMs: Int? = null,
    @SerialName("measured_bitrate_bps") val measuredBitrateBps: ULong? = null,
    @SerialName("packet_loss_ratio") val packetLossRatio: Float? = null,
    @SerialName("packets_sent") val packetsSent: ULong = 0uL,
    @SerialName("pushed_frames") val pushedFrames: ULong = 0uL,
    @SerialName("dropped_tx_frames") val droppedTxFrames: ULong = 0uL,
    @SerialName("reconnect_attempt") val reconnectAttempt: Int? = null
)

@Serializable
data class ReceivingStatus(
    val enabled: Boolean = false,
    val muted: Boolean = false,
    val gain: Float = 1.0f,
    val active: Boolean = false,
    @SerialName("source_device_id") val sourceDeviceId: String? = null,
    @SerialName("source_device_name") val sourceDeviceName: String? = null,
    val codec: String? = null,
    @SerialName("level_l") val levelL: Float = 0f,
    @SerialName("level_r") val levelR: Float = 0f,
    @SerialName("latency_ms") val latencyMs: Int? = null,
    @SerialName("measured_bitrate_bps") val measuredBitrateBps: ULong? = null,
    @SerialName("packet_loss_ratio") val packetLossRatio: Float? = null,
    @SerialName("buffer_depth_ms") val bufferDepthMs: Int = 0,
    @SerialName("packets_received") val packetsReceived: ULong = 0uL,
    @SerialName("overflow_drops") val overflowDrops: ULong = 0uL
)

@Serializable
data class RemoteMicControl(
    @SerialName("mic_request_seq") val micRequestSeq: ULong = 0uL,
    @SerialName("requested_mic_enabled") val requestedMicEnabled: Boolean? = null,
    @SerialName("requested_target_device_id") val requestedTargetDeviceId: String? = null,
    @SerialName("input_request_seq") val inputRequestSeq: ULong = 0uL,
    @SerialName("requested_input_device_id") val requestedInputDeviceId: String? = null
)

@Serializable
data class RemotePlaybackControl(
    @SerialName("playback_request_seq") val playbackRequestSeq: ULong = 0uL,
    @SerialName("requested_playback_enabled") val requestedPlaybackEnabled: Boolean? = null,
    @SerialName("requested_source_device_id") val requestedSourceDeviceId: String? = null
)

@Serializable
data class RemoteVideoControl(
    @SerialName("video_request_seq") val videoRequestSeq: ULong = 0uL,
    val width: Int = 0,
    val height: Int = 0,
    val fps: Int = 0,
    @SerialName("bitrate_kbps") val bitrateKbps: Int = 0,
    @SerialName("lens_index") val lensIndex: Int? = null,
    val mirrored: Boolean? = null,
    @SerialName("zoom_tenths") val zoomTenths: Int? = null,
    val stabilization: Boolean? = null,
    @SerialName("subscription_seq") val subscriptionSeq: ULong = 0uL,
    @SerialName("video_subscribed") val videoSubscribed: Boolean = true,
    @SerialName("keyframe_request_seq") val keyframeRequestSeq: ULong = 0uL
)

@Serializable
data class TallyState(
    @SerialName("on_program") val onProgram: Boolean = false,
    @SerialName("on_preview") val onPreview: Boolean = false
) {
    val isActive: Boolean get() = onProgram || onPreview
}

@Serializable
data class MobileCoreSnapshot(
    @SerialName("local_device_id") val localDeviceId: String = "",
    @SerialName("local_device_name") val localDeviceName: String = "Android",
    @SerialName("service_port") val servicePort: Int = 8899,
    @SerialName("bonjour_service_type") val bonjourServiceType: String = "_airrelay._udp",
    @SerialName("bonjour_txt_records") val bonjourTxtRecords: Map<String, String> = emptyMap(),
    @SerialName("discovered_peers") val discoveredPeers: List<DiscoveredPeer> = emptyList(),
    @SerialName("paired_devices") val pairedDevices: List<PairedDevice> = emptyList(),
    @SerialName("active_pairing") val activePairing: ActivePairing? = null,
    @SerialName("last_pairing_outcome") val lastPairingOutcome: String? = null,
    val streaming: StreamingStatus = StreamingStatus(),
    val receiving: ReceivingStatus = ReceivingStatus(),
    @SerialName("remote_mic_control") val remoteMicControl: RemoteMicControl = RemoteMicControl(),
    @SerialName("remote_playback_control") val remotePlaybackControl: RemotePlaybackControl = RemotePlaybackControl(),
    @SerialName("remote_video_control") val remoteVideoControl: RemoteVideoControl = RemoteVideoControl(),
    @SerialName("inbound_tally") val inboundTally: TallyState = TallyState(),
    @SerialName("last_error") val lastError: String? = null
)

enum class PeerDeviceKind(val label: String) {
    WINDOWS("Windows"),
    ANDROID("Android"),
    IOS("iOS"),
    MACOS("macOS"),
    LINUX("Linux"),
    UNKNOWN("局域网设备");

    companion object {
        fun fromWire(raw: String): PeerDeviceKind = when (raw.trim().lowercase()) {
            "windows" -> WINDOWS
            "android" -> ANDROID
            "ios", "iphone", "ipad" -> IOS
            "macos", "mac", "darwin" -> MACOS
            "linux" -> LINUX
            else -> UNKNOWN
        }
    }
}

/**
 * Refined form-factor icon aligned 1-to-1 with Windows desktop `DeviceIconKind` (`PC / Mac / 手机 / Pad`).
 */
enum class DeviceIconKind(val wireKey: String, val label: String) {
    PC("pc", "PC"),
    MAC("mac", "Mac"),
    PHONE("phone", "手机"),
    PAD("pad", "Pad");

    companion object {
        fun fromKey(raw: String?): DeviceIconKind? =
            entries.firstOrNull { it.wireKey.equals(raw?.trim(), ignoreCase = true) }

        fun infer(kind: PeerDeviceKind, name: String): DeviceIconKind {
            val lower = name.lowercase()
            if (lower.contains("ipad") || lower.contains("pad") || lower.contains("tablet") || lower.contains("galaxy tab")) {
                return PAD
            }
            return when (kind) {
                PeerDeviceKind.MACOS -> MAC
                PeerDeviceKind.IOS, PeerDeviceKind.ANDROID -> PHONE
                PeerDeviceKind.WINDOWS, PeerDeviceKind.LINUX, PeerDeviceKind.UNKNOWN -> PC
            }
        }
    }
}

enum class AppTab(val title: String) {
    STREAM("串流"),
    VIDEO("视频"),
    DEVICES("设备"),
    SETTINGS("设置")
}

enum class AudioBitratePreset(val kbps: Int, val shortLabel: String, val label: String) {
    OPUS_64(64, "64k", "Opus 64 kbps"),
    OPUS_128(128, "128k", "Opus 128 kbps"),
    OPUS_192(192, "192k", "Opus 192 kbps"),
    OPUS_320(320, "320k", "Opus 320 kbps"),
    LOSSLESS_PCM(0, "无损", "无损 PCM · 1.54 Mbps"),
    HIRES_PCM_24(2304, "24-bit", "Hi-Res 24-bit · 2.30 Mbps");

    val isLossless: Boolean get() = this == LOSSLESS_PCM || this == HIRES_PCM_24
    val isHiRes24Bit: Boolean get() = this == HIRES_PCM_24
    val primaryTierSelection: AudioBitratePreset get() = if (isLossless) LOSSLESS_PCM else this

    companion object {
        val primaryTiers = listOf(OPUS_64, OPUS_128, OPUS_192, OPUS_320, LOSSLESS_PCM)
        fun fromKbps(kbps: Int): AudioBitratePreset = entries.firstOrNull { it.kbps == kbps } ?: OPUS_128
    }
}

enum class IdleAutoStopPreset(val minutes: Int, val shortLabel: String, val label: String) {
    MIN_5(5, "5分", "5 分钟"),
    MIN_15(15, "15分", "15 分钟"),
    MIN_30(30, "30分", "30 分钟"),
    MIN_60(60, "60分", "60 分钟"),
    NEVER(0, "从不", "从不自动关闭");

    val timeoutSeconds: Long? get() = if (minutes > 0) minutes * 60L else null

    companion object {
        fun fromMinutes(minutes: Int): IdleAutoStopPreset = entries.firstOrNull { it.minutes == minutes } ?: MIN_15
    }
}

enum class MaxReconnectAttemptsPreset(val attempts: Int, val shortLabel: String, val label: String) {
    TIMES_3(3, "3次", "3 次"),
    TIMES_5(5, "5次", "5 次"),
    TIMES_10(10, "10次", "10 次"),
    UNLIMITED(0, "不限", "不限制");

    companion object {
        fun fromAttempts(attempts: Int): MaxReconnectAttemptsPreset =
            entries.firstOrNull { it.attempts == attempts } ?: TIMES_5
    }
}

enum class AppAppearanceMode(val key: String, val label: String) {
    SYSTEM("system", "自动"),
    DARK("dark", "深色"),
    LIGHT("light", "浅色");

    companion object {
        fun fromKey(key: String?): AppAppearanceMode = entries.firstOrNull { it.key == key } ?: DARK
    }
}

enum class AudioCaptureMode(val wireKey: String, val shortTitle: String, val title: String) {
    MICROPHONE("microphone", "麦克风", "麦克风"),
    SYSTEM_AUDIO("system_audio", "系统音", "系统内录"),
    MIXED("mixed", "混合", "麦克风 + 系统音");

    val usesMicrophone: Boolean get() = this == MICROPHONE || this == MIXED
    val usesSystemAudio: Boolean get() = this == SYSTEM_AUDIO || this == MIXED

    companion object {
        fun fromKey(raw: String?): AudioCaptureMode =
            entries.firstOrNull { it.wireKey == raw } ?: MICROPHONE
    }
}

enum class VideoSourceMode(val shortTitle: String, val title: String) {
    CAMERA("摄像头", "摄像头采集"),
    SCREEN_BROADCAST("录屏", "屏幕录制")
}

enum class VideoResolutionPreset(val width: Int, val height: Int, val label: String) {
    HD_720P(1280, 720, "720p"),
    FHD_1080P(1920, 1080, "1080p")
}

enum class VideoFpsPreset(val fps: Int, val label: String) {
    FPS_30(30, "30 fps"),
    FPS_60(60, "60 fps");

    companion object {
        fun fromFps(fps: Int): VideoFpsPreset = if (fps >= 50) FPS_60 else FPS_30
    }
}

enum class VideoBitratePreset(val bps: Int, val shortLabel: String, val label: String) {
    MBPS_2(2_000_000, "2M", "2 Mbps"),
    MBPS_4(4_000_000, "4M", "4 Mbps"),
    MBPS_6(6_000_000, "6M", "6 Mbps"),
    MBPS_10(10_000_000, "10M", "10 Mbps"),
    MBPS_12(12_000_000, "12M", "12 Mbps"),
    MBPS_16(16_000_000, "16M", "16 Mbps");

    companion object {
        fun fromBps(bps: Int): VideoBitratePreset =
            entries.minByOrNull { kotlin.math.abs(it.bps - bps) } ?: MBPS_4
    }
}

data class DiagnosticLogEntry(
    val timestamp: String,
    val message: String,
    val isWarning: Boolean = false
)

data class VideoStreamTelemetry(
    val active: Boolean = false,
    val sourceLabel: String = "未开启",
    val width: Int = 0,
    val height: Int = 0,
    val fps: Int = 0,
    val bitrateBps: Long = 0,
    val framesSent: Long = 0,
    val droppedFrames: Long = 0,
    val targetEndpoint: String? = null
) {
    val resolutionLabel: String
        get() = if (width > 0 && height > 0) "${width}×${height}" else "—"
}

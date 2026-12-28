import Foundation

/// Startup configuration sent as JSON to `airrelay_ios_create`.
struct IosCoreConfigPayload: Encodable {
    let deviceName: String
    let storagePath: String
    let preferredPort: UInt16
    let transportHint: String
    let encryptedTransport: Bool

    enum CodingKeys: String, CodingKey {
        case deviceName = "device_name"
        case storagePath = "storage_path"
        case preferredPort = "preferred_port"
        case transportHint = "transport_hint"
        case encryptedTransport = "encrypted_transport"
    }
}

enum PeerDeviceKind: String, Equatable {
    case windows
    case android
    case ios
    case macos
    case linux
    case unknown

    init(rawWireValue: String) {
        switch rawWireValue.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() {
        case "windows":
            self = .windows
        case "android":
            self = .android
        case "ios", "iphone", "ipad":
            self = .ios
        case "macos", "mac", "darwin":
            self = .macos
        case "linux":
            self = .linux
        default:
            self = .unknown
        }
    }

    var assetName: String {
        switch self {
        case .windows: return "DeviceWindowsLogo"
        case .android: return "DeviceAndroidLogo"
        case .ios, .macos: return "DeviceAppleLogo"
        case .linux: return "DeviceLinuxLogo"
        case .unknown: return "DeviceDesktop"
        }
    }

    var displayLabel: String {
        switch self {
        case .windows: return "Windows"
        case .android: return "Android"
        case .ios: return "iOS"
        case .macos: return "macOS"
        case .linux: return "Linux"
        case .unknown: return "局域网设备"
        }
    }
}

enum AppVersionHelper {
    static let currentAppVersion: String = {
        let bundleVersion = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String
        let trimmed = bundleVersion?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return trimmed.isEmpty ? "0.1.0" : trimmed
    }()

    static let currentProtocolVersion: String = "1.0"

    static func normalizedVersionText(_ raw: String?) -> String? {
        guard let raw else { return nil }
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        return trimmed.hasPrefix("v") || trimmed.hasPrefix("V") ? "v\(trimmed.dropFirst())" : "v\(trimmed)"
    }

    static func displayVersion(appVersion: String?, protocolVersion: String?) -> String? {
        if let app = normalizedVersionText(appVersion) {
            return app
        }
        if let proto = normalizedVersionText(protocolVersion) {
            return proto
        }
        return nil
    }

    static func isVersionLower(_ remote: String, than local: String) -> Bool {
        let lhs = parseComponents(remote)
        let rhs = parseComponents(local)
        guard !lhs.isEmpty, !rhs.isEmpty else { return false }
        let count = max(lhs.count, rhs.count)
        for index in 0..<count {
            let l = index < lhs.count ? lhs[index] : 0
            let r = index < rhs.count ? rhs[index] : 0
            if l != r {
                return l < r
            }
        }
        return false
    }

    static func isOutdated(appVersion: String?, protocolVersion: String?, compatible: Bool) -> Bool {
        if !compatible {
            return true
        }
        if let app = appVersion?.trimmingCharacters(in: .whitespacesAndNewlines), !app.isEmpty {
            return isVersionLower(app, than: currentAppVersion)
        }
        if let proto = protocolVersion?.trimmingCharacters(in: .whitespacesAndNewlines), !proto.isEmpty {
            return isVersionLower(proto, than: currentProtocolVersion)
        }
        return false
    }

    private static func parseComponents(_ raw: String) -> [Int] {
        let cleaned = raw
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .trimmingCharacters(in: CharacterSet(charactersIn: "vV"))
            .split(separator: "-").first
            .map(String.init) ?? ""
        return cleaned.split(separator: ".").compactMap { Int($0) }
    }
}

struct IosDiscoveredPeer: Decodable, Identifiable, Equatable {
    let deviceId: String
    let deviceName: String
    let deviceKind: String
    let address: String
    let transportBadge: String
    let protocolVersion: String
    let appVersion: String?
    let compatible: Bool
    let isPaired: Bool
    let canReceiveAudio: Bool

    var id: String { deviceId }
    var resolvedDeviceKind: PeerDeviceKind { PeerDeviceKind(rawWireValue: deviceKind) }
    var displayVersionText: String? {
        AppVersionHelper.displayVersion(appVersion: appVersion, protocolVersion: protocolVersion)
    }
    var isVersionOutdated: Bool {
        AppVersionHelper.isOutdated(
            appVersion: appVersion,
            protocolVersion: protocolVersion,
            compatible: compatible
        )
    }

    enum CodingKeys: String, CodingKey {
        case deviceId = "device_id"
        case deviceName = "device_name"
        case deviceKind = "device_kind"
        case address
        case transportBadge = "transport_badge"
        case protocolVersion = "protocol_version"
        case appVersion = "app_version"
        case compatible
        case isPaired = "is_paired"
        case canReceiveAudio = "can_receive_audio"
    }
}

struct IosPairedDevice: Decodable, Identifiable, Equatable {
    let deviceId: String
    let displayName: String
    let deviceKind: String
    let address: String
    let transportBadge: String
    let protocolVersion: String?
    let appVersion: String?
    let compatible: Bool
    let online: Bool
    let isStreamingTarget: Bool

    var id: String { deviceId }
    var resolvedDeviceKind: PeerDeviceKind { PeerDeviceKind(rawWireValue: deviceKind) }
    var displayVersionText: String? {
        AppVersionHelper.displayVersion(appVersion: appVersion, protocolVersion: protocolVersion)
    }
    var isVersionOutdated: Bool {
        AppVersionHelper.isOutdated(
            appVersion: appVersion,
            protocolVersion: protocolVersion,
            compatible: compatible
        )
    }

    enum CodingKeys: String, CodingKey {
        case deviceId = "device_id"
        case displayName = "display_name"
        case deviceKind = "device_kind"
        case address
        case transportBadge = "transport_badge"
        case protocolVersion = "protocol_version"
        case appVersion = "app_version"
        case compatible
        case online
        case isStreamingTarget = "is_streaming_target"
    }
}

struct IosActivePairing: Decodable, Identifiable, Equatable {
    let pairingId: UInt64
    let peerDeviceId: String
    let peerName: String
    let peerDeviceKind: String
    let peerAddress: String
    let codeGrouped: String
    let localConfirmed: Bool
    let remoteConfirmed: Bool
    let remainingSeconds: UInt64

    var id: UInt64 { pairingId }
    var resolvedDeviceKind: PeerDeviceKind { PeerDeviceKind(rawWireValue: peerDeviceKind) }

    enum CodingKeys: String, CodingKey {
        case pairingId = "pairing_id"
        case peerDeviceId = "peer_device_id"
        case peerName = "peer_name"
        case peerDeviceKind = "peer_device_kind"
        case peerAddress = "peer_address"
        case codeGrouped = "code_grouped"
        case localConfirmed = "local_confirmed"
        case remoteConfirmed = "remote_confirmed"
        case remainingSeconds = "remaining_seconds"
    }
}

struct IosStreamingStatus: Decodable, Equatable {
    let active: Bool
    let targetDeviceId: String?
    let targetDeviceName: String?
    let targetAddress: String?
    let status: String
    let codec: String?
    let encryptedTransport: Bool
    let testToneEnabled: Bool
    let bitrateKbps: UInt16
    let levelL: Float
    let levelR: Float
    let latencyMs: UInt32?
    let measuredBitrateBps: UInt64?
    let packetLossRatio: Float?
    let packetsSent: UInt64
    let pushedFrames: UInt64
    let droppedTxFrames: UInt64
    let reconnectAttempt: UInt32?

    enum CodingKeys: String, CodingKey {
        case active
        case targetDeviceId = "target_device_id"
        case targetDeviceName = "target_device_name"
        case targetAddress = "target_address"
        case status
        case codec
        case encryptedTransport = "encrypted_transport"
        case testToneEnabled = "test_tone_enabled"
        case bitrateKbps = "bitrate_kbps"
        case levelL = "level_l"
        case levelR = "level_r"
        case latencyMs = "latency_ms"
        case measuredBitrateBps = "measured_bitrate_bps"
        case packetLossRatio = "packet_loss_ratio"
        case packetsSent = "packets_sent"
        case pushedFrames = "pushed_frames"
        case droppedTxFrames = "dropped_tx_frames"
        case reconnectAttempt = "reconnect_attempt"
    }

    static let empty = IosStreamingStatus(
        active: false,
        targetDeviceId: nil,
        targetDeviceName: nil,
        targetAddress: nil,
        status: "idle",
        codec: nil,
        encryptedTransport: false,
        testToneEnabled: false,
        bitrateKbps: 128,
        levelL: 0,
        levelR: 0,
        latencyMs: nil,
        measuredBitrateBps: nil,
        packetLossRatio: nil,
        packetsSent: 0,
        pushedFrames: 0,
        droppedTxFrames: 0,
        reconnectAttempt: nil
    )

    var statusLabel: String {
        let modeLabel = encryptedTransport ? "QUIC 加密" : "局域网直连"
        switch status {
        case "idle":
            return "未串流"
        case "connecting":
            return encryptedTransport ? "正在建立 QUIC 加密连接..." : "正在建立局域网连接..."
        case "connected":
            if let codec {
                return "正在串流（\(codec) · \(modeLabel)）"
            }
            return "正在串流（\(modeLabel)）"
        case "reconnecting":
            if let attempt = reconnectAttempt {
                return "网络波动，正在第 \(attempt) 次重连..."
            }
            return "正在重连..."
        case "rejected_unpaired":
            return "对端拒绝连接（未配对）"
        default:
            return status
        }
    }
}

struct IosReceivingStatus: Decodable, Equatable {
    let enabled: Bool
    let muted: Bool
    let gain: Float
    let active: Bool
    let sourceDeviceId: String?
    let sourceDeviceName: String?
    let codec: String?
    let levelL: Float
    let levelR: Float
    let latencyMs: UInt32?
    let measuredBitrateBps: UInt64?
    let packetLossRatio: Float?
    let bufferDepthMs: UInt32
    let packetsReceived: UInt64
    let overflowDrops: UInt64

    enum CodingKeys: String, CodingKey {
        case enabled
        case muted
        case gain
        case active
        case sourceDeviceId = "source_device_id"
        case sourceDeviceName = "source_device_name"
        case codec
        case levelL = "level_l"
        case levelR = "level_r"
        case latencyMs = "latency_ms"
        case measuredBitrateBps = "measured_bitrate_bps"
        case packetLossRatio = "packet_loss_ratio"
        case bufferDepthMs = "buffer_depth_ms"
        case packetsReceived = "packets_received"
        case overflowDrops = "overflow_drops"
    }

    static let empty = IosReceivingStatus(
        enabled: false,
        muted: false,
        gain: 1.0,
        active: false,
        sourceDeviceId: nil,
        sourceDeviceName: nil,
        codec: nil,
        levelL: 0,
        levelR: 0,
        latencyMs: nil,
        measuredBitrateBps: nil,
        packetLossRatio: nil,
        bufferDepthMs: 0,
        packetsReceived: 0,
        overflowDrops: 0
    )
}

struct IosRemoteMicControl: Decodable, Equatable {
    let micRequestSeq: UInt64
    let requestedMicEnabled: Bool?
    let requestedTargetDeviceId: String?
    let inputRequestSeq: UInt64
    let requestedInputDeviceId: String?

    enum CodingKeys: String, CodingKey {
        case micRequestSeq = "mic_request_seq"
        case requestedMicEnabled = "requested_mic_enabled"
        case requestedTargetDeviceId = "requested_target_device_id"
        case inputRequestSeq = "input_request_seq"
        case requestedInputDeviceId = "requested_input_device_id"
    }
}

struct IosRemotePlaybackControl: Decodable, Equatable {
    let playbackRequestSeq: UInt64
    let requestedPlaybackEnabled: Bool?
    let requestedSourceDeviceId: String?

    enum CodingKeys: String, CodingKey {
        case playbackRequestSeq = "playback_request_seq"
        case requestedPlaybackEnabled = "requested_playback_enabled"
        case requestedSourceDeviceId = "requested_source_device_id"
    }
}

struct IosTallyState: Decodable, Equatable {
    let onProgram: Bool
    let onPreview: Bool

    var isActive: Bool { onProgram || onPreview }

    enum CodingKeys: String, CodingKey {
        case onProgram = "on_program"
        case onPreview = "on_preview"
    }
}

struct IosRemoteVideoControl: Decodable, Equatable {
    struct ReceiverState: Decodable, Equatable {
        let subscribed: Bool
        let keyframeRequestSeq: UInt64

        enum CodingKeys: String, CodingKey {
            case subscribed
            case keyframeRequestSeq = "keyframe_request_seq"
        }
    }

    let videoRequestSeq: UInt64
    let width: UInt16
    let height: UInt16
    let fps: UInt16
    let bitrateKbps: UInt16
    let lensIndex: UInt8?
    let mirrored: Bool?
    let zoomTenths: UInt16?
    let stabilization: Bool?
    let subscriptionSeq: UInt64
    let videoSubscribed: Bool
    let keyframeRequestSeq: UInt64
    let receiverStates: [String: ReceiverState]?

    enum CodingKeys: String, CodingKey {
        case videoRequestSeq = "video_request_seq"
        case width
        case height
        case fps
        case bitrateKbps = "bitrate_kbps"
        case lensIndex = "lens_index"
        case mirrored
        case zoomTenths = "zoom_tenths"
        case stabilization
        case subscriptionSeq = "subscription_seq"
        case videoSubscribed = "video_subscribed"
        case keyframeRequestSeq = "keyframe_request_seq"
        case receiverStates = "receiver_states"
    }
}

struct IosRemoteInputDevicePayload: Encodable {
    let id: String
    let name: String
    let isDefault: Bool

    enum CodingKeys: String, CodingKey {
        case id
        case name
        case isDefault = "is_default"
    }
}

struct IosCoreSnapshot: Decodable, Equatable {
    let localDeviceId: String
    let localDeviceName: String
    let servicePort: UInt16
    let bonjourServiceType: String
    let bonjourTxtRecords: [String: String]
    let discoveredPeers: [IosDiscoveredPeer]
    let pairedDevices: [IosPairedDevice]
    let activePairing: IosActivePairing?
    let lastPairingOutcome: String?
    let streaming: IosStreamingStatus
    let receiving: IosReceivingStatus
    let remoteMicControl: IosRemoteMicControl?
    let remotePlaybackControl: IosRemotePlaybackControl?
    let remoteVideoControl: IosRemoteVideoControl?
    let inboundTally: IosTallyState?
    let lastError: String?

    enum CodingKeys: String, CodingKey {
        case localDeviceId = "local_device_id"
        case localDeviceName = "local_device_name"
        case servicePort = "service_port"
        case bonjourServiceType = "bonjour_service_type"
        case bonjourTxtRecords = "bonjour_txt_records"
        case discoveredPeers = "discovered_peers"
        case pairedDevices = "paired_devices"
        case activePairing = "active_pairing"
        case lastPairingOutcome = "last_pairing_outcome"
        case streaming
        case receiving
        case remoteMicControl = "remote_mic_control"
        case remotePlaybackControl = "remote_playback_control"
        case remoteVideoControl = "remote_video_control"
        case inboundTally = "inbound_tally"
        case lastError = "last_error"
    }
}

struct AudioInputDeviceOption: Identifiable, Equatable {
    let id: String
    let portUID: String
    let dataSourceID: Int?
    let name: String
    let subtitle: String
    let symbolName: String
}

enum AudioBitratePreset: UInt16, CaseIterable, Identifiable {
    case opus64 = 64
    case opus128 = 128
    case opus192 = 192
    case opus320 = 320
    case losslessPcm = 0
    case hiresPcm24 = 2304

    /// Five primary tiers matching Windows desktop Settings (`64k / 128k / 192k / 320k / 无损`).
    static let primaryTiers: [AudioBitratePreset] = [
        .opus64, .opus128, .opus192, .opus320, .losslessPcm
    ]

    var id: UInt16 { rawValue }

    var isLossless: Bool {
        self == .losslessPcm || self == .hiresPcm24
    }

    var isHiRes24Bit: Bool {
        self == .hiresPcm24
    }

    var primaryTierSelection: AudioBitratePreset {
        isLossless ? .losslessPcm : self
    }

    var shortLabel: String {
        switch self {
        case .opus64: return "64k"
        case .opus128: return "128k"
        case .opus192: return "192k"
        case .opus320: return "320k"
        case .losslessPcm: return "无损"
        case .hiresPcm24: return "24-bit"
        }
    }

    var label: String {
        switch self {
        case .opus64: return "Opus 64 kbps"
        case .opus128: return "Opus 128 kbps"
        case .opus192: return "Opus 192 kbps"
        case .opus320: return "Opus 320 kbps"
        case .losslessPcm: return "无损 PCM · 1.54 Mbps"
        case .hiresPcm24: return "Hi-Res 24-bit · 2.30 Mbps"
        }
    }

    static func formatMeasuredBitrate(_ bps: UInt64) -> String {
        if bps >= 1_000_000 {
            return String(format: "%.2f Mbps", Double(bps) / 1_000_000.0)
        }
        return "\(bps / 1000) kbps"
    }
}

enum AudioOutputRoutePreference: String, CaseIterable, Identifiable {
    /// Automatically uses connected headphones/Bluetooth/USB DAC, and forces bottom loudspeaker
    /// instead of the quiet phone earpiece whenever using built-in audio.
    case autoSpeaker
    /// Forces loud bottom built-in speaker even if another route is available.
    case speaker
    /// Uses the phone earpiece receiver for private listening.
    case receiver

    var id: String { rawValue }

    var title: String {
        switch self {
        case .autoSpeaker: return "智能外放 / 耳机"
        case .speaker: return "外放扬声器"
        case .receiver: return "听筒"
        }
    }

    var symbolName: String {
        switch self {
        case .autoSpeaker: return "hifispeaker.2.fill"
        case .speaker: return "speaker.wave.3.fill"
        case .receiver: return "iphone.gen3"
        }
    }
}

enum AudioCaptureMode: String, CaseIterable, Identifiable {
    case microphone
    case systemAudio
    case mixed

    var id: String { rawValue }

    var usesMicrophone: Bool {
        self == .microphone || self == .mixed
    }

    var usesSystemAudio: Bool {
        self == .systemAudio || self == .mixed
    }

    var shortTitle: String {
        switch self {
        case .microphone: return "麦克风"
        case .systemAudio: return "系统音"
        case .mixed: return "混合"
        }
    }

    var title: String {
        switch self {
        case .microphone: return "麦克风"
        case .systemAudio: return "系统内录"
        case .mixed: return "麦克风 + 系统音"
        }
    }
}

enum VideoSourceMode: String, CaseIterable, Identifiable {
    case camera
    case screenBroadcast

    var id: String { rawValue }

    var usesReplayKitBroadcast: Bool {
        self == .screenBroadcast
    }

    var title: String {
        switch self {
        case .camera: return "摄像头采集"
        case .screenBroadcast: return "屏幕录制"
        }
    }

    var shortTitle: String {
        switch self {
        case .camera: return "摄像头"
        case .screenBroadcast: return "录屏"
        }
    }

    var symbolName: String {
        switch self {
        case .camera: return "camera.fill"
        case .screenBroadcast: return "record.circle"
        }
    }
}

enum VideoResolutionPreset: String, CaseIterable, Identifiable {
    case p720
    case p1080

    var id: String { rawValue }

    var label: String {
        switch self {
        case .p720: return "720p"
        case .p1080: return "1080p"
        }
    }

    var dimensions: (width: Int, height: Int) {
        switch self {
        case .p720: return (720, 1280)
        case .p1080: return (1080, 1920)
        }
    }
}

enum VideoFpsPreset: Int, CaseIterable, Identifiable {
    case fps30 = 30
    case fps60 = 60

    var id: Int { rawValue }

    var label: String { "\(rawValue) fps" }
}

enum VideoBitratePreset: Int, CaseIterable, Identifiable {
    case mbps2 = 2_000_000
    case mbps4 = 4_000_000
    case mbps6 = 6_000_000
    case mbps10 = 10_000_000

    var id: Int { rawValue }

    var label: String { "\(rawValue / 1_000_000) Mbps" }
}

enum IdleAutoStopPreset: Int, CaseIterable, Identifiable {
    case min5 = 5
    case min15 = 15
    case min30 = 30
    case min60 = 60
    case never = 0

    var id: Int { rawValue }

    var shortLabel: String {
        switch self {
        case .min5: return "5分"
        case .min15: return "15分"
        case .min30: return "30分"
        case .min60: return "60分"
        case .never: return "从不"
        }
    }

    var label: String {
        switch self {
        case .min5: return "5 分钟"
        case .min15: return "15 分钟"
        case .min30: return "30 分钟"
        case .min60: return "60 分钟"
        case .never: return "从不自动关闭"
        }
    }

    var timeoutSeconds: TimeInterval? {
        rawValue > 0 ? TimeInterval(rawValue * 60) : nil
    }
}

enum MaxReconnectAttemptsPreset: Int, CaseIterable, Identifiable {
    case times3 = 3
    case times5 = 5
    case times10 = 10
    case unlimited = 0

    var id: Int { rawValue }

    var shortLabel: String {
        switch self {
        case .times3: return "3次"
        case .times5: return "5次"
        case .times10: return "10次"
        case .unlimited: return "不限"
        }
    }

    var label: String {
        switch self {
        case .times3: return "3 次"
        case .times5: return "5 次"
        case .times10: return "10 次"
        case .unlimited: return "不限制"
        }
    }
}

enum AppTab: String, CaseIterable, Identifiable {
    case stream
    case video
    case devices
    case settings

    var id: String { rawValue }

    var title: String {
        switch self {
        case .stream: return "串流"
        case .video: return "视频"
        case .devices: return "设备"
        case .settings: return "设置"
        }
    }

    var symbolName: String {
        switch self {
        case .stream: return "waveform"
        case .video: return "video"
        case .devices: return "desktopcomputer"
        case .settings: return "gearshape"
        }
    }
}

enum AppAppearanceMode: String, CaseIterable, Identifiable {
    case system
    case dark
    case light

    var id: String { rawValue }

    var label: String {
        switch self {
        case .system: return "跟随系统"
        case .dark: return "深色"
        case .light: return "浅色"
        }
    }
}

enum DenoiseLevelPreset: UInt8, CaseIterable, Identifiable {
    case off = 0
    case standard = 1
    case strong = 2

    var id: UInt8 { rawValue }

    var label: String {
        switch self {
        case .off: return "关闭"
        case .standard: return "标准"
        case .strong: return "强力"
        }
    }
}

struct IosEventLogEntry: Identifiable, Equatable {
    let id = UUID()
    let timestamp: String
    let message: String
    let isWarning: Bool
}

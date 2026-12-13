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

struct IosDiscoveredPeer: Decodable, Identifiable, Equatable {
    let deviceId: String
    let deviceName: String
    let deviceKind: String
    let address: String
    let transportBadge: String
    let protocolVersion: String
    let compatible: Bool
    let isPaired: Bool
    let canReceiveAudio: Bool

    var id: String { deviceId }

    enum CodingKeys: String, CodingKey {
        case deviceId = "device_id"
        case deviceName = "device_name"
        case deviceKind = "device_kind"
        case address
        case transportBadge = "transport_badge"
        case protocolVersion = "protocol_version"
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
    let online: Bool
    let isStreamingTarget: Bool

    var id: String { deviceId }

    enum CodingKeys: String, CodingKey {
        case deviceId = "device_id"
        case displayName = "display_name"
        case deviceKind = "device_kind"
        case address
        case transportBadge = "transport_badge"
        case online
        case isStreamingTarget = "is_streaming_target"
    }
}

struct IosActivePairing: Decodable, Identifiable, Equatable {
    let pairingId: UInt64
    let peerDeviceId: String
    let peerName: String
    let peerAddress: String
    let codeGrouped: String
    let localConfirmed: Bool
    let remoteConfirmed: Bool
    let remainingSeconds: UInt64

    var id: UInt64 { pairingId }

    enum CodingKeys: String, CodingKey {
        case pairingId = "pairing_id"
        case peerDeviceId = "peer_device_id"
        case peerName = "peer_name"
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
            return "未推流"
        case "connecting":
            return encryptedTransport ? "正在建立 QUIC 加密连接..." : "正在建立局域网连接..."
        case "connected":
            if let codec {
                return "正在推流（\(codec) · \(modeLabel)）"
            }
            return "正在推流（\(modeLabel)）"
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
        measuredBitrateBps: nil,
        packetLossRatio: nil,
        bufferDepthMs: 0,
        packetsReceived: 0,
        overflowDrops: 0
    )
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

    var id: UInt16 { rawValue }

    var shortLabel: String {
        switch self {
        case .opus64: return "64k"
        case .opus128: return "128k"
        case .opus192: return "192k"
        case .opus320: return "320k"
        case .losslessPcm: return "PCM"
        }
    }

    var label: String {
        switch self {
        case .opus64: return "64 kbps"
        case .opus128: return "128 kbps"
        case .opus192: return "192 kbps"
        case .opus320: return "320 kbps"
        case .losslessPcm: return "无损 PCM"
        }
    }
}

enum AppTab: String, CaseIterable, Identifiable {
    case stream
    case devices
    case status
    case settings

    var id: String { rawValue }

    var title: String {
        switch self {
        case .stream: return "推流"
        case .devices: return "设备"
        case .status: return "状态"
        case .settings: return "设置"
        }
    }

    var symbolName: String {
        switch self {
        case .stream: return "waveform"
        case .devices: return "desktopcomputer"
        case .status: return "waveform.path.ecg"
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

struct IosEventLogEntry: Identifiable, Equatable {
    let id = UUID()
    let timestamp: String
    let message: String
    let isWarning: Bool
}

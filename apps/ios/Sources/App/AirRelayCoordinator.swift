import AVFoundation
import Foundation
import Network
import SwiftUI
import UIKit

enum MicPermissionState: Equatable {
    case undetermined
    case granted
    case denied

    var label: String {
        switch self {
        case .undetermined: return "未请求"
        case .granted: return "已授权"
        case .denied: return "已拒绝"
        }
    }
}

/// Application orchestration layer connecting Apple HIG SwiftUI views, Rust core bridge,
/// native Bonjour discovery, low-latency `RemoteIO` mic capture, and PC audio playback.
@MainActor
final class AirRelayCoordinator: ObservableObject {
    @Published var currentTab: AppTab = .stream
    @Published private(set) var isSessionActive: Bool = false
    @Published private(set) var isPausedByInterruption: Bool = false
    @Published private(set) var interruptionReason: String?
    @Published private(set) var idleCountdownSeconds: Int?
    @Published private(set) var powerSavingNotice: String?
    @Published private(set) var snapshot: IosCoreSnapshot?
    @Published private(set) var bonjourPublishing = false
    @Published private(set) var micPermission: MicPermissionState = .undetermined
    @Published var cameraPermission: MicPermissionState = .undetermined
    @Published private(set) var captureDiagnostics: MicrophoneCaptureDiagnostics = .idle
    @Published private(set) var playbackDiagnostics: AudioPlaybackDiagnostics = .idle
    @Published var videoTelemetry: VideoStreamTelemetry = .idle
    @Published var isBroadcastReceiving: Bool = false
    @Published var availableCameraLenses: [CameraLensOption] = []
    @Published private(set) var routeChangeCount: UInt64 = 0
    @Published private(set) var lastPollDurationMs: Double = 0
    @Published private(set) var availableInputDevices: [AudioInputDeviceOption] = []
    @Published private(set) var selectedInputDeviceId: String?
    @Published private(set) var activeOutputDeviceName: String = "iPhone 外放扬声器"
    @Published private(set) var activeOutputDeviceSymbol: String = "speaker.wave.3.fill"
    @Published private(set) var audioSessionSummary: String = "—"
    @Published private(set) var eventLogs: [IosEventLogEntry] = []

    @Published var selectedTargetDeviceId: String?
    @Published var localDeviceName: String = UIDevice.current.name
    @Published var remoteDeviceAliases: [String: String] = [:]
    @Published var enabledRemoteServiceIds: Set<String> = []
    @Published var sendTargetDeviceIds: Set<String> = []
    @Published var receiveSourceDeviceIds: Set<String> = []
    @Published var selectedBitrate: AudioBitratePreset = .opus128
    @Published var denoiseLevel: DenoiseLevelPreset = .off
    @Published var encryptedTransport: Bool = false
    @Published var micEnabled: Bool = true
    @Published var audioCaptureMode: AudioCaptureMode = .microphone
    @Published var micGainPercent: Double = 100.0
    @Published var playbackEnabled: Bool = false
    @Published var playbackMuted: Bool = false
    @Published var playbackGainPercent: Double = 100.0
    @Published var outputRoutePreference: AudioOutputRoutePreference = .autoSpeaker
    @Published var videoEnabled: Bool = false
    @Published var videoSourceMode: VideoSourceMode = .camera
    @Published var videoResolution: VideoResolutionPreset = .p720
    @Published var videoFps: VideoFpsPreset = .fps60
    @Published var videoBitrate: VideoBitratePreset = .mbps10
    @Published var selectedCameraLensId: String?
    @Published var cameraMirrored: Bool = true
    @Published var torchEnabled: Bool = false
    @Published var broadcastSystemAudioEnabled: Bool = true
    @Published var autoResumeAfterInterruption: Bool = true
    @Published var autoStartStreamingOnLaunch: Bool = false
    @Published var autoStartTargetDeviceId: String?
    @Published var restoreLastSessionStateOnly: Bool = true
    @Published var idleAutoStopPreset: IdleAutoStopPreset = .min15
    @Published var maxReconnectAttempts: MaxReconnectAttemptsPreset = .times5
    @Published var testToneEnabled: Bool = false
    @Published var diagnosticLoggingEnabled: Bool = false
    @Published var hapticsEnabled: Bool = true
    @Published var appearanceMode: AppAppearanceMode = .dark
    @Published var bannerError: String?
    @Published var copiedDiagnosticsNotice: Bool = false
    @Published var isRefreshingDiscovery: Bool = false
    @Published var showDiagnosticsSheet: Bool = false

    enum DefaultsKey {
        static let encryptedTransport = "airrelay.encrypted_transport"
        static let localDeviceName = "airrelay.local_device_name"
        static let remoteDeviceAliases = "airrelay.remote_device_aliases"
        static let selectedTarget = "airrelay.selected_target_device_id"
        static let enabledRemoteServices = "airrelay.enabled_remote_service_ids"
        static let sendTargetDevices = "airrelay.send_target_device_ids"
        static let receiveSourceDevices = "airrelay.receive_source_device_ids"
        static let selectedBitrate = "airrelay.selected_bitrate_kbps"
        static let denoiseLevel = "airrelay.denoise_level"
        static let micEnabled = "airrelay.mic_enabled"
        static let audioCaptureMode = "airrelay.audio_capture_mode"
        static let micGainPercent = "airrelay.mic_gain_percent"
        static let selectedInputDevice = "airrelay.selected_input_device_id"
        static let playbackEnabled = "airrelay.playback_enabled"
        static let playbackMuted = "airrelay.playback_muted"
        static let playbackGainPercent = "airrelay.playback_gain_percent"
        static let outputRoutePreference = "airrelay.output_route_preference"
        static let videoEnabled = "airrelay.video_enabled"
        static let videoSourceMode = "airrelay.video_source_mode"
        static let videoResolution = "airrelay.video_resolution"
        static let videoFps = "airrelay.video_fps"
        static let videoBitrate = "airrelay.video_bitrate"
        static let selectedCameraLens = "airrelay.selected_camera_lens_id"
        static let cameraMirrored = "airrelay.camera_mirrored"
        static let broadcastSystemAudio = "airrelay.broadcast_system_audio"
        static let autoResumeAfterInterruption = "airrelay.auto_resume_after_interruption"
        static let autoStartStreamingOnLaunch = "airrelay.auto_start_streaming_on_launch"
        static let autoStartTargetDeviceId = "airrelay.auto_start_target_device_id"
        static let restoreLastSessionStateOnly = "airrelay.restore_last_session_state_only"
        static let lastSessionActive = "airrelay.last_session_active"
        static let idleAutoStopMinutes = "airrelay.idle_auto_stop_minutes"
        static let maxReconnectAttempts = "airrelay.max_reconnect_attempts"
        static let diagnosticLoggingEnabled = "airrelay.diagnostic_logging_enabled"
        static let hapticsEnabled = "airrelay.haptics_enabled"
        static let appearanceMode = "airrelay.appearance_mode"
    }

    private static let maxEventLogEntries = 80
    private static let timeFormatter: DateFormatter = {
        let formatter = DateFormatter()
        formatter.dateFormat = "HH:mm:ss"
        return formatter
    }()

    private let audioControlQueue = DispatchQueue(
        label: "com.airrelay.ios.audio-control",
        qos: .userInitiated
    )
    var bridge: AirRelayCoreBridge?
    private let bonjour = BonjourDiscoveryService()
    private let micCapture = MicrophoneCaptureService()
    let audioPlayback: AudioReceivePlaybackPort = AudioPlaybackService()
    private let interruptionMonitor = AudioInterruptionMonitor()
    private let hapticEngine = HapticFeedbackEngine()
    let cameraCapture = CameraCaptureService()
    let broadcastTriggerController = SystemBroadcastTriggerController()
    let videoEncoder = VideoHardwareEncoder()
    let videoSender = VideoUdpSender()
    let broadcastBridge = LocalBroadcastBridge()
    private let systemAudioMixBuffer = SystemAudioMixBuffer()
    private var routeObserver: NSObjectProtocol?
    private var pollTimer: Timer?
    private var periodicPollInFlight = false
    private var pollRevision: UInt64 = 0
    private var nextDiagnosticsUpdate: TimeInterval = 0
    private let pollQueue = DispatchQueue(label: "com.airrelay.ios.snapshot", qos: .utility)
    private var pendingResumeTask: Task<Void, Never>?
    private var isMicCapturing = false
    var isVideoStreaming = false
    var isVideoTabVisible = false
    var isInBackground = false
    var videoTargetDeviceId: String?
    var videoStartGeneration: UInt64 = 0
    var cameraRunMode: CameraRunMode = .off
    private var idleSince: Date?
    private var isPlaybackTransitioning = false
    private var desiredPlaybackRunning = false
    private var pendingPlaybackRestart = false
    private var lastReceivingActiveAt: CFAbsoluteTime = 0
    private var knownDiscoveredIds: Set<String> = []
    private var knownPairedIds: Set<String> = []
    private var hasPersistedRemoteServices = false
    private var wasSessionActiveOnLastRun = false
    private var hasAttemptedLaunchAutoStart = false
    private var lastObservedPairingOutcome: String?
    private let networkPathMonitor = NWPathMonitor()
    private let networkMonitorQueue = DispatchQueue(label: "com.airrelay.ios.network-path")
    private var lastNetworkInterfaceSignature: String?
    /// Remembered peer ID when an active mic session drops due to network switch so Bonjour
    /// rediscovery automatically resumes streaming once the peer is reachable again.
    private var resumeMicTargetOnRecovery: String?

    init() {
        loadPersistedPreferences()
        refreshMicPermissionState()
        refreshCameraPermissionState()
        availableCameraLenses = CameraCaptureService.discoverAvailableLenses()
        if selectedCameraLensId == nil || !availableCameraLenses.contains(where: { $0.id == selectedCameraLensId }) {
            selectedCameraLensId = availableCameraLenses.first?.id
        }
        refreshInputDevices(configureSessionIfNeeded: true)
        restoreSelectedInputDevice()
        MicrophoneCaptureService.applyOutputRoutePreference(outputRoutePreference)
        refreshActiveOutputRoute()
        installGlobalRouteObserver()
        wireVideoPipeline()
        startEngine()
        startNetworkPathMonitor()
    }

    private var lastRemoteMicRequestSeq: UInt64 = 0
    private var lastRemotePlaybackRequestSeq: UInt64 = 0
    private var lastRemoteInputRequestSeq: UInt64 = 0
    private var lastRemoteVideoRequestSeq: UInt64 = 0

    deinit {
        networkPathMonitor.cancel()
        pendingResumeTask?.cancel()
        interruptionMonitor.stop()
        broadcastBridge.stop()
        videoSender.stop()
        videoEncoder.stop()
        cameraCapture.stopPreview()
        if let routeObserver {
            NotificationCenter.default.removeObserver(routeObserver)
        }
        pollTimer?.invalidate()
        audioPlayback.stop(deactivateSession: false)
        micCapture.stop(deactivateSession: false)
        bonjour.stop()
    }

    private func loadPersistedPreferences() {
        let defaults = UserDefaults.standard
        encryptedTransport = defaults.bool(forKey: DefaultsKey.encryptedTransport)
        if let savedLocalName = defaults.string(forKey: DefaultsKey.localDeviceName),
           !savedLocalName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            localDeviceName = savedLocalName
        } else {
            localDeviceName = UIDevice.current.name
        }
        if let savedAliases = defaults.dictionary(forKey: DefaultsKey.remoteDeviceAliases) as? [String: String] {
            remoteDeviceAliases = savedAliases
        }
        selectedTargetDeviceId = defaults.string(forKey: DefaultsKey.selectedTarget)
        if let savedServices = defaults.stringArray(forKey: DefaultsKey.enabledRemoteServices) {
            enabledRemoteServiceIds = Set(savedServices)
            hasPersistedRemoteServices = true
        }
        if let savedSend = defaults.stringArray(forKey: DefaultsKey.sendTargetDevices) {
            sendTargetDeviceIds = Set(savedSend)
            hasPersistedRemoteServices = true
        } else if !enabledRemoteServiceIds.isEmpty {
            sendTargetDeviceIds = enabledRemoteServiceIds
        }
        if let savedReceive = defaults.stringArray(forKey: DefaultsKey.receiveSourceDevices) {
            receiveSourceDeviceIds = Set(savedReceive)
            hasPersistedRemoteServices = true
        } else if !enabledRemoteServiceIds.isEmpty {
            receiveSourceDeviceIds = enabledRemoteServiceIds
        }
        selectedInputDeviceId = defaults.string(forKey: DefaultsKey.selectedInputDevice)

        if defaults.object(forKey: DefaultsKey.selectedBitrate) != nil {
            let raw = UInt16(clamping: defaults.integer(forKey: DefaultsKey.selectedBitrate))
            selectedBitrate = AudioBitratePreset(rawValue: raw) ?? .opus128
        }
        if defaults.object(forKey: DefaultsKey.denoiseLevel) != nil {
            let raw = UInt8(clamping: defaults.integer(forKey: DefaultsKey.denoiseLevel))
            denoiseLevel = DenoiseLevelPreset(rawValue: raw) ?? .off
        }
        if defaults.object(forKey: DefaultsKey.micEnabled) != nil {
            micEnabled = defaults.bool(forKey: DefaultsKey.micEnabled)
        }
        if defaults.object(forKey: DefaultsKey.micGainPercent) != nil {
            micGainPercent = max(0.0, min(defaults.double(forKey: DefaultsKey.micGainPercent), 150.0))
        }
        if defaults.object(forKey: DefaultsKey.playbackEnabled) != nil {
            playbackEnabled = defaults.bool(forKey: DefaultsKey.playbackEnabled)
        }
        if defaults.object(forKey: DefaultsKey.playbackMuted) != nil {
            playbackMuted = defaults.bool(forKey: DefaultsKey.playbackMuted)
        }
        if defaults.object(forKey: DefaultsKey.playbackGainPercent) != nil {
            playbackGainPercent = max(0.0, min(defaults.double(forKey: DefaultsKey.playbackGainPercent), 200.0))
        }
        if let rawOutput = defaults.string(forKey: DefaultsKey.outputRoutePreference),
           let parsedOutput = AudioOutputRoutePreference(rawValue: rawOutput) {
            outputRoutePreference = parsedOutput
        }
        if let rawAudioMode = defaults.string(forKey: DefaultsKey.audioCaptureMode),
           let parsedAudioMode = AudioCaptureMode(rawValue: rawAudioMode) {
            audioCaptureMode = parsedAudioMode
        }
        if defaults.object(forKey: DefaultsKey.videoEnabled) != nil {
            videoEnabled = defaults.bool(forKey: DefaultsKey.videoEnabled)
        }
        if let rawVideoSource = defaults.string(forKey: DefaultsKey.videoSourceMode) {
            if rawVideoSource == "systemAudioOnly" {
                audioCaptureMode = .systemAudio
                videoSourceMode = .screenBroadcast
            } else if let parsedSource = VideoSourceMode(rawValue: rawVideoSource) {
                videoSourceMode = parsedSource
            }
        }
        if let rawRes = defaults.string(forKey: DefaultsKey.videoResolution),
           let parsedRes = VideoResolutionPreset(rawValue: rawRes) {
            videoResolution = parsedRes
        }
        if defaults.object(forKey: DefaultsKey.videoFps) != nil,
           let parsedFps = VideoFpsPreset(rawValue: defaults.integer(forKey: DefaultsKey.videoFps)) {
            videoFps = parsedFps
        }
        if defaults.object(forKey: DefaultsKey.videoBitrate) != nil,
           let parsedBitrate = VideoBitratePreset(rawValue: defaults.integer(forKey: DefaultsKey.videoBitrate)) {
            videoBitrate = parsedBitrate
        }
        selectedCameraLensId = defaults.string(forKey: DefaultsKey.selectedCameraLens)
        if defaults.object(forKey: DefaultsKey.cameraMirrored) != nil {
            cameraMirrored = defaults.bool(forKey: DefaultsKey.cameraMirrored)
        }
        if defaults.object(forKey: DefaultsKey.broadcastSystemAudio) != nil {
            broadcastSystemAudioEnabled = defaults.bool(forKey: DefaultsKey.broadcastSystemAudio)
        }
        if defaults.object(forKey: DefaultsKey.autoResumeAfterInterruption) != nil {
            autoResumeAfterInterruption = defaults.bool(forKey: DefaultsKey.autoResumeAfterInterruption)
        }
        autoStartStreamingOnLaunch = defaults.bool(forKey: DefaultsKey.autoStartStreamingOnLaunch)
        autoStartTargetDeviceId = defaults.string(forKey: DefaultsKey.autoStartTargetDeviceId)
        if defaults.object(forKey: DefaultsKey.restoreLastSessionStateOnly) != nil {
            restoreLastSessionStateOnly = defaults.bool(forKey: DefaultsKey.restoreLastSessionStateOnly)
        }
        wasSessionActiveOnLastRun = defaults.bool(forKey: DefaultsKey.lastSessionActive)
        if defaults.object(forKey: DefaultsKey.idleAutoStopMinutes) != nil,
           let parsedIdle = IdleAutoStopPreset(rawValue: defaults.integer(forKey: DefaultsKey.idleAutoStopMinutes)) {
            idleAutoStopPreset = parsedIdle
        }
        if defaults.object(forKey: DefaultsKey.maxReconnectAttempts) != nil,
           let parsedReconnect = MaxReconnectAttemptsPreset(rawValue: defaults.integer(forKey: DefaultsKey.maxReconnectAttempts)) {
            maxReconnectAttempts = parsedReconnect
        }
        if defaults.object(forKey: DefaultsKey.diagnosticLoggingEnabled) != nil {
            diagnosticLoggingEnabled = defaults.bool(forKey: DefaultsKey.diagnosticLoggingEnabled)
        }
        if defaults.object(forKey: DefaultsKey.hapticsEnabled) != nil {
            hapticsEnabled = defaults.bool(forKey: DefaultsKey.hapticsEnabled)
        }
        if let rawMode = defaults.string(forKey: DefaultsKey.appearanceMode),
           let parsedMode = AppAppearanceMode(rawValue: rawMode) {
            appearanceMode = parsedMode
        }
    }

    private func restoreSelectedInputDevice() {
        guard let savedId = selectedInputDeviceId,
              let option = availableInputDevices.first(where: { $0.id == savedId }) else {
            return
        }
        try? micCapture.selectInputDevice(option)
    }

    var selectedInputDeviceName: String {
        if let id = selectedInputDeviceId,
           let matched = availableInputDevices.first(where: { $0.id == id }) {
            return matched.name
        }
        return availableInputDevices.first?.name ?? "默认系统麦克风"
    }

    /// Unified one-way LAN latency from either outbound mic stream or inbound PC stream.
    var effectiveLatencyMs: UInt32? {
        snapshot?.streaming.latencyMs ?? snapshot?.receiving.latencyMs
    }

    var selectedCameraLens: CameraLensOption? {
        if let id = selectedCameraLensId,
           let matched = availableCameraLenses.first(where: { $0.id == id }) {
            return matched
        }
        return availableCameraLenses.first
    }

    /// True when the streaming session is armed (`isSessionActive`) but no media channel is actively
    /// capturing, sending, or receiving (so the idle power-saving countdown should tick).
    var isSessionCurrentlyIdle: Bool {
        guard isSessionActive && !isPausedByInterruption else { return false }
        let hasActiveAudioTx = isMicCapturing || testToneEnabled || (wantsBroadcastSystemAudio && isBroadcastReceiving)
        let hasActiveAudioRx = playbackEnabled && (snapshot?.receiving.active == true)
        let hasActiveVideoOrBroadcast = isVideoStreaming && (videoSourceMode == .camera || isBroadcastReceiving)
        return !hasActiveAudioTx && !hasActiveAudioRx && !hasActiveVideoOrBroadcast
    }

    var wantsBroadcastSystemAudio: Bool {
        (micEnabled && audioCaptureMode.usesSystemAudio)
            || (videoEnabled && videoSourceMode == .screenBroadcast && broadcastSystemAudioEnabled)
    }

    var needsReplayKitBroadcast: Bool {
        (videoEnabled && videoSourceMode == .screenBroadcast)
            || (micEnabled && audioCaptureMode.usesSystemAudio)
    }

    var hasOnlineSendTarget: Bool {
        sendTargetDevices.contains(where: \.online)
    }

    var primaryOnlineSendTargetId: String? {
        if let selectedId = selectedTargetDeviceId,
           sendTargetDevices.contains(where: { $0.deviceId == selectedId && $0.online }) {
            return selectedId
        }
        return sendTargetDevices.first(where: \.online)?.deviceId
    }

    var hasOnlineReceiveSource: Bool {
        receiveSourceDevices.contains(where: \.online) || (snapshot?.receiving.active == true)
    }

    /// True when the master stream switch is ON, but no selected remote device is currently
    /// online/connected. All capture & playback hardware stays suspended to prevent heat/battery drain.
    var isWaitingForPeerConnection: Bool {
        isSessionActive && !isPausedByInterruption && !hasOnlineSendTarget && !hasOnlineReceiveSource
    }

    /// True when the CoreAudio output unit should run — only when PC audio is actively arriving
    /// OR as a silent `.playback + .mixWithOthers` background keep-alive while ReplayKit broadcast is active.
    var needsAudioOutputUnitRunning: Bool {
        guard isSessionActive && !isPausedByInterruption else { return false }
        let activePcAudio = playbackEnabled && !receiveSourceDeviceIds.isEmpty && (snapshot?.receiving.active == true)
        return activePcAudio || (needsReplayKitBroadcast && broadcastBridge.isBroadcastReceiving)
    }

    var formattedIdleCountdown: String? {
        guard let sec = idleCountdownSeconds else { return nil }
        let mins = sec / 60
        let rem = sec % 60
        return String(format: "%02d:%02d", mins, rem)
    }

    var activeVideoPort: UInt16 {
        VideoUdpSender.videoPort(forServicePort: snapshot?.servicePort ?? 8899)
    }

    private func wireVideoPipeline() {
        let encoder = videoEncoder
        let sender = videoSender
        cameraCapture.onPixelBuffer = { pixelBuffer, pts in
            encoder.encode(pixelBuffer: pixelBuffer, presentationTime: pts)
        }
        cameraCapture.onFrameRateUnavailable = { [weak self] lensName, fps in
            Task { @MainActor [weak self] in
                self?.bannerError = String.localizedStringWithFormat(
                    NSLocalizedString("%@ 不支持当前分辨率下的 %d fps，请切换镜头或选择 30 fps", comment: ""),
                    NSLocalizedString(lensName, comment: "Camera lens name"), fps
                )
            }
        }
        videoEncoder.onEncodedFrame = { frame in
            sender.sendEncodedFrame(frame)
        }
        broadcastBridge.onVideoChunk = { frameId, chunkIdx, chunkCnt, tsUs, width, height, flags, payload in
            sender.relayPreChunkedPacket(
                frameId: frameId,
                chunkIndex: chunkIdx,
                chunkCount: chunkCnt,
                timestampUs: tsUs,
                width: width,
                height: height,
                flags: flags,
                chunkPayload: payload
            )
        }
    }

    func syncBroadcastAudioForwardingFlag() {
        let forwardVideo = isSessionActive
            && !isPausedByInterruption
            && isVideoStreaming
            && videoEnabled
            && videoSourceMode == .screenBroadcast
            && isVideoTargetSubscribed
        let useMixed = isMicCapturing && wantsBroadcastSystemAudio && audioCaptureMode == .mixed
        systemAudioMixBuffer.setMixedMode(useMixed)

        let forwardAudio = isSessionActive
            && !isPausedByInterruption
            && wantsBroadcastSystemAudio
            && (!isMicCapturing || useMixed)
        broadcastBridge.setCaptureModes(
            forwardVideo: forwardVideo,
            forwardSystemAudio: forwardAudio
        )
    }

    /// Ensures the Rust outbound audio transport is running whenever either hardware mic OR
    /// ReplayKit `.audioApp` system audio needs to stream to the paired PC.
    func syncOutboundAudioTransportIfNeeded(targetId: String?) {
        guard let bridge else { return }
        let needAudioTransport = isSessionActive
            && !isPausedByInterruption
            && (micEnabled || wantsBroadcastSystemAudio)
        if needAudioTransport {
            if snapshot?.streaming.active != true, let targetId {
                try? bridge.startMicStream(deviceId: targetId)
            }
        } else {
            if snapshot?.streaming.active == true {
                bridge.stopMicStream()
            }
        }
    }

    var playbackGainDbText: String {
        if playbackMuted || playbackGainPercent <= 0.5 {
            return "静音"
        }
        let db = 20.0 * log10(playbackGainPercent / 100.0)
        if abs(db) < 0.2 {
            return "+0.0 dB"
        }
        return String(format: "%+.1f dB", db)
    }

    var preferredColorScheme: ColorScheme? {
        switch appearanceMode {
        case .system: return nil
        case .dark: return .dark
        case .light: return .light
        }
    }

    var enabledRemoteServices: [IosPairedDevice] {
        guard let paired = snapshot?.pairedDevices, !paired.isEmpty else {
            return []
        }
        return paired.filter { enabledRemoteServiceIds.contains($0.deviceId) }
    }

    var sendTargetDevices: [IosPairedDevice] {
        guard let paired = snapshot?.pairedDevices, !paired.isEmpty else {
            return []
        }
        return paired.filter { sendTargetDeviceIds.contains($0.deviceId) }
    }

    var receiveSourceDevices: [IosPairedDevice] {
        guard let paired = snapshot?.pairedDevices, !paired.isEmpty else {
            return []
        }
        return paired.filter { receiveSourceDeviceIds.contains($0.deviceId) }
    }

    var selectedTargetDevice: IosPairedDevice? {
        let sendTargets = sendTargetDevices
        if !sendTargets.isEmpty {
            if let selectedId = selectedTargetDeviceId,
               let matched = sendTargets.first(where: { $0.deviceId == selectedId }) {
                return matched
            }
            return sendTargets.first
        }
        let enabled = enabledRemoteServices
        guard !enabled.isEmpty else {
            return nil
        }
        if let selectedId = selectedTargetDeviceId,
           let matched = enabled.first(where: { $0.deviceId == selectedId }) {
            return matched
        }
        return enabled.first
    }

    func isRemoteServiceEnabled(_ deviceId: String) -> Bool {
        enabledRemoteServiceIds.contains(deviceId)
    }

    func isSendTargetEnabled(_ deviceId: String) -> Bool {
        sendTargetDeviceIds.contains(deviceId)
    }

    func isReceiveSourceEnabled(_ deviceId: String) -> Bool {
        receiveSourceDeviceIds.contains(deviceId)
    }

    var activeStreamingTarget: IosPairedDevice? {
        guard let targetId = snapshot?.streaming.targetDeviceId else { return nil }
        return snapshot?.pairedDevices.first(where: { $0.deviceId == targetId })
    }

    var currentMicDbText: String {
        let streaming = snapshot?.streaming ?? .empty
        guard streaming.active else { return "-∞ dB" }
        let peak = max(streaming.levelL, streaming.levelR)
        guard peak > 0.0005 else { return "-∞ dB" }
        let db = 20.0 * log10(Double(peak))
        return String(format: "%.1f dB", max(-60.0, db))
    }

    var micGainDbText: String {
        if micGainPercent <= 0.5 {
            return "静音"
        }
        let ratio = micGainPercent / 100.0
        let db = 20.0 * log10(ratio)
        if abs(db) < 0.2 {
            return "+0.0 dB"
        }
        return String(format: "%+.1f dB", db)
    }

    private func startEngine() {
        let storagePath = Self.pairedDevicesStoragePath()
        let config = IosCoreConfigPayload(
            deviceName: localDeviceName,
            storagePath: storagePath,
            preferredPort: 8899,
            transportHint: "wifi",
            encryptedTransport: encryptedTransport
        )

        do {
            let coreBridge = try AirRelayCoreBridge(config: config)
            self.bridge = coreBridge

            // Push all restored UserDefaults preferences into Rust BEFORE the first pollSnapshot().
            // Both mic sending and PC audio receiving stay gated until the master stream switch is turned on.
            coreBridge.setBitrateKbps(selectedBitrate.rawValue)
            coreBridge.setDenoiseLevel(denoiseLevel.rawValue)
            coreBridge.setEncryptedTransport(encryptedTransport)
            coreBridge.setPlaybackEnabled(false)
            coreBridge.setPlaybackMuted(playbackMuted)
            coreBridge.setPlaybackGain(Float(playbackGainPercent / 100.0))

            if let initial = coreBridge.pollSnapshot() {
                self.snapshot = initial
                syncSelectedTarget(from: initial.pairedDevices)
                pushInputDevicesToCore()
                appendLog(
                    "核心就绪 端口 \(initial.servicePort) · 已加载 \(initial.pairedDevices.count) 台已配对设备 · \(selectedBitrate.shortLabel)"
                )
                startBonjour(with: initial)
            }

            micCapture.setInputGain(Float(micGainPercent / 100.0))
            micCapture.setMuted(!micEnabled)
            micCapture.onInputsChanged = { [weak self] in
                Task { @MainActor in
                    self?.refreshInputDevices(configureSessionIfNeeded: false)
                }
            }
            micCapture.onInterrupted = { [weak self] reason in
                Task { @MainActor in
                    guard let self else { return }
                    self.stopMicChannelOnly()
                    self.bannerError = reason
                    self.appendLog(reason, isWarning: true)
                }
            }

            let mixBuf = systemAudioMixBuffer
            broadcastBridge.onSystemAudioSamples = { [weak coreBridge] ptr, count in
                mixBuf.routeSystemAudio(samples: ptr, sampleCount: count) { outPtr, outCount in
                    coreBridge?.pushInterleavedAudio(samples: outPtr, sampleCount: outCount)
                }
            }
            syncBroadcastAudioForwardingFlag()

            interruptionMonitor.onYieldBegan = { [weak self] reason in
                Task { @MainActor in
                    self?.handleInterruptionBegan(reason: reason)
                }
            }
            interruptionMonitor.onYieldEnded = { [weak self] in
                Task { @MainActor in
                    self?.handleInterruptionEnded()
                }
            }
            interruptionMonitor.onMediaServicesReset = { [weak self] in
                Task { @MainActor in
                    self?.handleMediaServicesReset()
                }
            }
            interruptionMonitor.start()

            schedulePeriodicPoll()

            attemptLaunchAutoStartIfNeeded()
        } catch {
            bannerError = error.localizedDescription
            appendLog("启动核心引擎失败：\(error.localizedDescription)", isWarning: true)
        }
    }

    private func startBonjour(with initial: IosCoreSnapshot) {
        bonjour.onPeerResolved = { [weak self] ip, port, txt in
            Task { @MainActor in
                self?.bridge?.upsertDiscoveredPeer(hostIP: ip, port: port, txtRecords: txt)
                self?.pollTick()
            }
        }
        bonjour.onPeerRemoved = { [weak self] deviceId in
            Task { @MainActor in
                self?.bridge?.removeDiscoveredPeer(deviceId: deviceId)
                self?.pollTick()
            }
        }
        bonjour.onPublishStateChanged = { [weak self] publishing, errorMessage in
            Task { @MainActor in
                guard let self else { return }
                let changed = self.bonjourPublishing != publishing
                self.bonjourPublishing = publishing
                if changed && publishing {
                    self.appendLog("Bonjour 局域网广播已发布 (\(initial.bonjourServiceType))")
                }
                if let errorMessage {
                    guard UIApplication.shared.applicationState == .active else {
                        self.bonjour.pauseBrowsing(markRepublishNeeded: true)
                        return
                    }
                    self.bannerError = errorMessage
                    self.appendLog(errorMessage, isWarning: true)
                }
            }
        }
        bonjour.onBrowseError = { [weak self] _, errorMessage in
            Task { @MainActor in
                guard let self else { return }
                guard UIApplication.shared.applicationState == .active else {
                    self.bonjour.pauseBrowsing()
                    return
                }
                self.bannerError = errorMessage
                self.appendLog(errorMessage, isWarning: true)
            }
        }
        bonjour.start(
            serviceType: initial.bonjourServiceType,
            serviceName: localDeviceName,
            port: initial.servicePort,
            txtRecords: mergedBonjourTxtRecords(from: initial.bonjourTxtRecords)
        )
    }

    private func mergedBonjourTxtRecords(from base: [String: String]) -> [String: String] {
        var records = base
        records["name"] = localDeviceName
        records["av"] = AppVersionHelper.currentAppVersion
        return records
    }

    func displayName(for device: IosPairedDevice) -> String {
        if let alias = remoteDeviceAliases[device.deviceId]?.trimmingCharacters(in: .whitespacesAndNewlines),
           !alias.isEmpty {
            return alias
        }
        return device.displayName
    }

    func updateLocalDeviceName(_ rawName: String) {
        let trimmed = rawName.trimmingCharacters(in: .whitespacesAndNewlines)
        let resolved = trimmed.isEmpty ? UIDevice.current.name : trimmed
        guard resolved != localDeviceName else { return }

        triggerHaptic(.light)
        localDeviceName = resolved
        if trimmed.isEmpty {
            UserDefaults.standard.removeObject(forKey: DefaultsKey.localDeviceName)
        } else {
            UserDefaults.standard.set(resolved, forKey: DefaultsKey.localDeviceName)
        }

        if let current = snapshot {
            bonjour.start(
                serviceType: current.bonjourServiceType,
                serviceName: resolved,
                port: current.servicePort,
                txtRecords: mergedBonjourTxtRecords(from: current.bonjourTxtRecords)
            )
        }
        appendLog("本机名称已修改为：\(resolved)")
    }

    func renameRemoteDevice(deviceId: String, newName: String) {
        let trimmed = newName.trimmingCharacters(in: .whitespacesAndNewlines)
        triggerHaptic(.light)
        if trimmed.isEmpty {
            remoteDeviceAliases.removeValue(forKey: deviceId)
            appendLog("已恢复远端设备默认名称")
        } else {
            remoteDeviceAliases[deviceId] = trimmed
            appendLog("远端设备已重命名为：\(trimmed)")
        }
        UserDefaults.standard.set(remoteDeviceAliases, forKey: DefaultsKey.remoteDeviceAliases)
    }

    func handleScenePhaseChanged(_ phase: ScenePhase) {
        switch phase {
        case .background:
            isInBackground = true
            reconcileCameraCapture()
            bonjour.pauseBrowsing()
            appendLog("应用进入后台，已暂停局域网主动扫描")
        case .active:
            isInBackground = false
            reconcileCameraCapture()
            if let currentBanner = bannerError,
               currentBanner.hasPrefix("局域网扫描受限") || currentBanner.hasPrefix("局域网广播失败") {
                bannerError = nil
            }
            bonjour.resumeBrowsing()
        case .inactive:
            break
        @unknown default:
            break
        }
    }

    private func schedulePeriodicPoll() {
        let hasLiveHardware = isMicCapturing
            || isVideoStreaming
            || audioPlayback.isRunning
            || (snapshot?.receiving.active == true)
            || (snapshot?.activePairing != nil)
        let interval = hasLiveHardware ? 0.1 : 0.5
        let timer = Timer.scheduledTimer(withTimeInterval: interval, repeats: false) { [weak self] _ in
            Task { @MainActor in
                guard let self else { return }
                self.schedulePeriodicPoll()
                self.pollPeriodically()
            }
        }
        timer.tolerance = interval * 0.2
        pollTimer = timer
    }

    private func pollPeriodically() {
        guard !periodicPollInFlight, let bridge else { return }
        periodicPollInFlight = true
        let revision = pollRevision
        pollQueue.async { [weak self, bridge] in
            let next = bridge.pollSnapshot()
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.periodicPollInFlight = false
                guard self.pollRevision == revision, self.bridge === bridge, let next else { return }
                self.applySnapshot(next, tickStart: CFAbsoluteTimeGetCurrent())
            }
        }
    }

    private func pollTick() {
        let tickStart = CFAbsoluteTimeGetCurrent()
        pollRevision &+= 1
        guard let bridge, let next = bridge.pollSnapshot() else { return }
        applySnapshot(next, tickStart: tickStart)
    }

    private func applySnapshot(_ next: IosCoreSnapshot, tickStart: CFAbsoluteTime) {
        guard let bridge else { return }
        let previousVideoControl = snapshot?.remoteVideoControl
        if snapshot != next {
            snapshot = next
        }

        syncSelectedTarget(from: next.pairedDevices)

        if let preset = AudioBitratePreset(rawValue: next.streaming.bitrateKbps),
           preset != selectedBitrate {
            selectedBitrate = preset
            UserDefaults.standard.set(Int(preset.rawValue), forKey: DefaultsKey.selectedBitrate)
        }

        if next.receiving.muted != playbackMuted {
            playbackMuted = next.receiving.muted
            UserDefaults.standard.set(next.receiving.muted, forKey: DefaultsKey.playbackMuted)
        }

        if let remoteMic = next.remoteMicControl {
            if remoteMic.micRequestSeq != lastRemoteMicRequestSeq {
                lastRemoteMicRequestSeq = remoteMic.micRequestSeq
                if let wantMic = remoteMic.requestedMicEnabled {
                    micEnabled = wantMic
                    UserDefaults.standard.set(wantMic, forKey: DefaultsKey.micEnabled)
                    if wantMic {
                        let targetId = remoteMic.requestedTargetDeviceId
                            ?? selectedTargetDeviceId
                            ?? next.pairedDevices.first?.deviceId
                        if let targetId {
                            sendTargetDeviceIds.insert(targetId)
                            enabledRemoteServiceIds.insert(targetId)
                            if selectedTargetDeviceId == nil {
                                selectedTargetDeviceId = targetId
                            }
                            isSessionActive = true
                            startMicChannelIfPermitted(to: targetId)
                            appendLog("远端 PC 已启用本机输入轨（麦克风）")
                        }
                    } else {
                        stopMicChannelOnly()
                        appendLog("远端 PC 已关闭本机输入轨（麦克风）")
                    }
                }
            }
            if remoteMic.inputRequestSeq != lastRemoteInputRequestSeq {
                lastRemoteInputRequestSeq = remoteMic.inputRequestSeq
                refreshInputDevices(configureSessionIfNeeded: true)
                if let desiredId = remoteMic.requestedInputDeviceId,
                   let match = availableInputDevices.first(where: { $0.id == desiredId }) {
                    selectInputDevice(match)
                } else if let first = availableInputDevices.first {
                    selectInputDevice(first)
                }
            }
        }

        if let remotePlayback = next.remotePlaybackControl,
           remotePlayback.playbackRequestSeq != lastRemotePlaybackRequestSeq {
            lastRemotePlaybackRequestSeq = remotePlayback.playbackRequestSeq
            if let wantPlay = remotePlayback.requestedPlaybackEnabled {
                playbackEnabled = wantPlay
                UserDefaults.standard.set(wantPlay, forKey: DefaultsKey.playbackEnabled)
                if wantPlay {
                    if let sourceId = remotePlayback.requestedSourceDeviceId {
                        receiveSourceDeviceIds.insert(sourceId)
                        enabledRemoteServiceIds.insert(sourceId)
                        if selectedTargetDeviceId == nil {
                            selectedTargetDeviceId = sourceId
                        }
                    }
                    isSessionActive = true
                    bridge.setPlaybackEnabled(true)
                    if needsAudioOutputUnitRunning {
                        syncPlaybackEngineAsync(wantEnabled: true, bridge: bridge)
                    }
                    appendLog("远端 PC 已启用本机输出轨播放")
                } else {
                    bridge.setPlaybackEnabled(false)
                    if !needsAudioOutputUnitRunning && audioPlayback.isRunning {
                        syncPlaybackEngineAsync(wantEnabled: false, bridge: bridge)
                    }
                    appendLog("远端 PC 已停止本机输出轨播放")
                }
            }
        }

        if let remoteVideo = next.remoteVideoControl,
           remoteVideo.videoRequestSeq != lastRemoteVideoRequestSeq {
            lastRemoteVideoRequestSeq = remoteVideo.videoRequestSeq
            if remoteVideo.height >= 1080 {
                videoResolution = .p1080
                UserDefaults.standard.set(videoResolution.rawValue, forKey: DefaultsKey.videoResolution)
            } else if remoteVideo.height > 0 {
                videoResolution = .p720
                UserDefaults.standard.set(videoResolution.rawValue, forKey: DefaultsKey.videoResolution)
            }
            if remoteVideo.fps >= 60 {
                videoFps = .fps60
                UserDefaults.standard.set(videoFps.rawValue, forKey: DefaultsKey.videoFps)
            } else if remoteVideo.fps > 0 {
                videoFps = .fps30
                UserDefaults.standard.set(videoFps.rawValue, forKey: DefaultsKey.videoFps)
            }
            if let mirrored = remoteVideo.mirrored {
                cameraMirrored = mirrored
                UserDefaults.standard.set(mirrored, forKey: DefaultsKey.cameraMirrored)
            }
            if let lensIdx = remoteVideo.lensIndex,
               Int(lensIdx) < availableCameraLenses.count {
                selectedCameraLensId = availableCameraLenses[Int(lensIdx)].id
                UserDefaults.standard.set(selectedCameraLensId, forKey: DefaultsKey.selectedCameraLens)
            }
            if let zoomTenths = remoteVideo.zoomTenths {
                cameraCapture.setZoomFactor(CGFloat(zoomTenths) / 10.0)
            }
            if let stab = remoteVideo.stabilization {
                cameraCapture.setStabilizationEnabled(stab)
            }
            applyCameraAndEncoderConfig()
            appendLog("远端 PC 已更新摄像头采集与硬件编码参数")
        }

        if let target = videoTargetDeviceId, isVideoStreaming {
            let previousReceiver = previousVideoControl?.receiverStates?[target]
            let receiver = next.remoteVideoControl?.receiverStates?[target]
            if (previousReceiver?.subscribed ?? true) != isVideoTargetSubscribed {
                reconcileCameraCapture()
                syncBroadcastAudioForwardingFlag()
                appendLog(isVideoTargetSubscribed ? "远端 PC 已恢复视频订阅" : "远端 PC 已暂停视频订阅")
            }
            if isVideoTargetSubscribed && receiver?.keyframeRequestSeq != previousReceiver?.keyframeRequestSeq {
                forceVideoKeyframe()
            }
        }

        for peer in next.discoveredPeers {
            if knownDiscoveredIds.insert(peer.deviceId).inserted {
                appendLog("mDNS 发现局域网设备：\(peer.deviceName) (\(peer.address))")
            }
        }
        if let outcome = next.lastPairingOutcome, outcome != lastObservedPairingOutcome {
            lastObservedPairingOutcome = outcome
            appendLog(outcome)
        }

        if isMicCapturing && !next.streaming.active {
            micCapture.stop(deactivateSession: !audioPlayback.isRunning)
            isMicCapturing = false
            captureDiagnostics = .idle
            reconcilePlaybackSessionProfileIfNeeded()
            appendLog("远端或本机已终止麦克风发送，串流保持待命")
        }
        if !next.streaming.active && testToneEnabled {
            testToneEnabled = false
        }

        // Power & thermal guard: never keep mic, camera, H.264 encoder, or speaker RemoteIO
        // running when no remote device is online/connected. Engage on-demand as soon as a peer
        // comes online or starts sending audio, and suspend cleanly when it goes offline.
        if isSessionActive && !isPausedByInterruption {
            if next.receiving.active {
                lastReceivingActiveAt = CFAbsoluteTimeGetCurrent()
            }

            if let onlineSendId = primaryOnlineSendTargetId {
                if micEnabled && audioCaptureMode.usesMicrophone && !isMicCapturing
                    && next.streaming.status != "reconnecting" {
                    startMicChannelIfPermitted(to: onlineSendId)
                }
                if micEnabled && audioCaptureMode.usesSystemAudio && !isBroadcastReceiving {
                    ensureSystemAudioBroadcastRunning(targetId: onlineSendId, promptIfNeeded: false)
                }
                if videoEnabled && !isVideoStreaming {
                    startVideoChannel(to: onlineSendId)
                }
            } else {
                if isMicCapturing || next.streaming.active {
                    stopMicChannelOnly()
                    bridge.stopMicStream()
                    appendLog("目标设备离线，已挂起音频采集进入零占用等待态")
                }
                if isVideoStreaming {
                    stopVideoChannelOnly()
                    appendLog("目标设备离线，已挂起视频采集与硬件编码")
                }
            }

            let wantOutputNow = needsAudioOutputUnitRunning
            if wantOutputNow && !audioPlayback.isRunning && !isPlaybackTransitioning {
                syncPlaybackEngineAsync(wantEnabled: true, bridge: bridge)
            } else if !wantOutputNow && audioPlayback.isRunning && !isPlaybackTransitioning {
                let idleSeconds = CFAbsoluteTimeGetCurrent() - lastReceivingActiveAt
                if idleSeconds >= 2.5 {
                    syncPlaybackEngineAsync(wantEnabled: false, bridge: bridge)
                }
            }
        }

        // Auto-resume mic streaming if a network switch previously triggered power-saving
        // standby and the target PC is now reachable again via Bonjour.
        if !isSessionActive,
           let recoveryTargetId = resumeMicTargetOnRecovery,
           next.pairedDevices.contains(where: { $0.deviceId == recoveryTargetId && $0.online }) {
            resumeMicTargetOnRecovery = nil
            selectedTargetDeviceId = recoveryTargetId
            micEnabled = true
            isSessionActive = true
            powerSavingNotice = nil
            startMicChannelIfPermitted(to: recoveryTargetId)
            appendLog("网络恢复并重新发现目标设备，已自动恢复音频推流")
        }

        // Enforce abnormal-disconnect max reconnect limit to prevent high-load retry loops.
        if isSessionActive && !isPausedByInterruption {
            let maxAttempts = maxReconnectAttempts.rawValue
            if maxAttempts > 0,
               let attempt = next.streaming.reconnectAttempt,
               attempt > UInt32(maxAttempts) {
                if micEnabled {
                    resumeMicTargetOnRecovery = next.streaming.targetDeviceId ?? selectedTargetDeviceId
                }
                enterPowerSavingStandby(
                    reason: String.localizedStringWithFormat(
                        NSLocalizedString("与目标设备异常断线且连续 %d 次重连失败，已自动暂停并在网络恢复后自动重连", comment: ""),
                        maxAttempts
                    )
                )
                return
            }
        }

        // Track session idleness and automatically enter power-saving mode after configured timeout.
        if isSessionCurrentlyIdle {
            if let timeoutSec = idleAutoStopPreset.timeoutSeconds {
                let start = idleSince ?? Date()
                if idleSince == nil {
                    idleSince = start
                }
                let elapsed = Date().timeIntervalSince(start)
                let remaining = max(0, Int((timeoutSec - elapsed).rounded(.up)))
                if idleCountdownSeconds != remaining {
                    idleCountdownSeconds = remaining
                }
                if elapsed >= timeoutSec {
                    enterPowerSavingStandby(
                        reason: String.localizedStringWithFormat(
                            NSLocalizedString("串流已闲置满 %@，已自动关闭串流进入省电状态", comment: ""),
                            NSLocalizedString(idleAutoStopPreset.label, comment: "Idle timeout")
                        )
                    )
                    return
                }
            } else {
                idleSince = nil
                if idleCountdownSeconds != nil {
                    idleCountdownSeconds = nil
                }
            }
        } else {
            idleSince = nil
            if idleCountdownSeconds != nil {
                idleCountdownSeconds = nil
            }
        }

        // PC audio receiving and silent ReplayKit background keep-alive share the output unit.
        let wantOutputUnit = needsAudioOutputUnitRunning
        if !isPlaybackTransitioning {
            if next.receiving.muted != playbackMuted {
                playbackMuted = next.receiving.muted
                UserDefaults.standard.set(next.receiving.muted, forKey: DefaultsKey.playbackMuted)
            }
            if (!isSessionActive || isPausedByInterruption || !playbackEnabled) && next.receiving.enabled {
                bridge.setPlaybackEnabled(false)
            }
            if wantOutputUnit != audioPlayback.isRunning {
                syncPlaybackEngineAsync(wantEnabled: wantOutputUnit, bridge: bridge)
            }
        }

        let now = ProcessInfo.processInfo.systemUptime
        if now >= nextDiagnosticsUpdate {
            nextDiagnosticsUpdate = now + 0.5
            let nextCapDiag = isMicCapturing ? micCapture.diagnosticsSnapshot() : .idle
            if captureDiagnostics != nextCapDiag {
                captureDiagnostics = nextCapDiag
            }
            let nextPbDiag = audioPlayback.diagnosticsSnapshot()
            if playbackDiagnostics != nextPbDiag {
                playbackDiagnostics = nextPbDiag
            }
            let elapsedMs = (CFAbsoluteTimeGetCurrent() - tickStart) * 1000.0
            if abs(lastPollDurationMs - elapsedMs) >= 0.2 {
                lastPollDurationMs = elapsedMs
            }
        }
        let nextVideoTel = isVideoStreaming ? videoSender.telemetrySnapshot() : .idle
        if videoTelemetry != nextVideoTel {
            videoTelemetry = nextVideoTel
        }
        let nextBroadcastActive = broadcastBridge.isBroadcastReceiving
        if isBroadcastReceiving != nextBroadcastActive {
            isBroadcastReceiving = nextBroadcastActive
        }
    }

    private func syncSelectedTarget(from paired: [IosPairedDevice]) {
        let pairedIds = Set(paired.map(\.deviceId))

        // Auto-enable newly paired remote services for both send & receive, and prune revoked ones.
        let newlyPaired = pairedIds.subtracting(knownPairedIds)
        var nextSend = sendTargetDeviceIds.intersection(pairedIds)
        var nextReceive = receiveSourceDeviceIds.intersection(pairedIds)

        if !hasPersistedRemoteServices && nextSend.isEmpty && nextReceive.isEmpty {
            if let current = selectedTargetDeviceId, pairedIds.contains(current) {
                nextSend.insert(current)
                nextReceive.insert(current)
            } else if let firstId = paired.first?.deviceId {
                nextSend.insert(firstId)
                nextReceive.insert(firstId)
            }
        } else if !knownPairedIds.isEmpty && !newlyPaired.isEmpty {
            nextSend.formUnion(newlyPaired)
            nextReceive.formUnion(newlyPaired)
        }
        knownPairedIds = pairedIds

        if let pinnedAutoId = autoStartTargetDeviceId, !pairedIds.contains(pinnedAutoId) {
            autoStartTargetDeviceId = nil
            UserDefaults.standard.removeObject(forKey: DefaultsKey.autoStartTargetDeviceId)
        }

        let prunedAliases = remoteDeviceAliases.filter { pairedIds.contains($0.key) }
        if prunedAliases != remoteDeviceAliases {
            remoteDeviceAliases = prunedAliases
            UserDefaults.standard.set(prunedAliases, forKey: DefaultsKey.remoteDeviceAliases)
        }

        let nextEnabled = nextSend.union(nextReceive)
        if nextSend != sendTargetDeviceIds || nextReceive != receiveSourceDeviceIds || nextEnabled != enabledRemoteServiceIds {
            sendTargetDeviceIds = nextSend
            receiveSourceDeviceIds = nextReceive
            enabledRemoteServiceIds = nextEnabled
            persistEnabledRemoteServices()
        }

        let priorityPool = !nextSend.isEmpty ? nextSend : nextEnabled
        let candidatePaired = paired.filter { priorityPool.contains($0.deviceId) }
        if let current = selectedTargetDeviceId,
           candidatePaired.contains(where: { $0.deviceId == current }) {
            return
        }
        let fallback = candidatePaired.first?.deviceId
        if selectedTargetDeviceId != fallback {
            selectedTargetDeviceId = fallback
            UserDefaults.standard.set(fallback, forKey: DefaultsKey.selectedTarget)
        }
    }

    private func persistEnabledRemoteServices() {
        hasPersistedRemoteServices = true
        let defaults = UserDefaults.standard
        defaults.set(Array(enabledRemoteServiceIds), forKey: DefaultsKey.enabledRemoteServices)
        defaults.set(Array(sendTargetDeviceIds), forKey: DefaultsKey.sendTargetDevices)
        defaults.set(Array(receiveSourceDeviceIds), forKey: DefaultsKey.receiveSourceDevices)
    }

    func setSendTargetEnabled(_ deviceId: String, enabled: Bool) {
        triggerSwitchHaptic()
        if enabled {
            sendTargetDeviceIds.insert(deviceId)
        } else {
            sendTargetDeviceIds.remove(deviceId)
        }
        reconcileRoutingAfterMutation(changedDeviceId: deviceId, actionLabel: enabled ? "已加入发送对象" : "已移出发送对象")
    }

    func setReceiveSourceEnabled(_ deviceId: String, enabled: Bool) {
        triggerSwitchHaptic()
        if enabled {
            receiveSourceDeviceIds.insert(deviceId)
        } else {
            receiveSourceDeviceIds.remove(deviceId)
        }
        reconcileRoutingAfterMutation(changedDeviceId: deviceId, actionLabel: enabled ? "已加入接收对象" : "已移出接收对象")
    }

    func setRemoteServiceEnabled(_ deviceId: String, enabled: Bool) {
        triggerSwitchHaptic()
        if enabled {
            sendTargetDeviceIds.insert(deviceId)
            receiveSourceDeviceIds.insert(deviceId)
        } else {
            sendTargetDeviceIds.remove(deviceId)
            receiveSourceDeviceIds.remove(deviceId)
        }
        reconcileRoutingAfterMutation(changedDeviceId: deviceId, actionLabel: enabled ? "已启用远端服务" : "已停用远端服务")
    }

    private func reconcileRoutingAfterMutation(changedDeviceId: String, actionLabel: String) {
        enabledRemoteServiceIds = sendTargetDeviceIds.union(receiveSourceDeviceIds)
        let priorityPool = !sendTargetDeviceIds.isEmpty ? sendTargetDeviceIds : enabledRemoteServiceIds
        if let current = selectedTargetDeviceId, priorityPool.contains(current) {
            // Keep current primary target.
        } else if priorityPool.contains(changedDeviceId) {
            selectedTargetDeviceId = changedDeviceId
            UserDefaults.standard.set(changedDeviceId, forKey: DefaultsKey.selectedTarget)
        } else {
            let nextPrimary = snapshot?.pairedDevices.first(where: {
                priorityPool.contains($0.deviceId)
            })?.deviceId
            selectedTargetDeviceId = nextPrimary
            UserDefaults.standard.set(nextPrimary, forKey: DefaultsKey.selectedTarget)
        }
        persistEnabledRemoteServices()

        if let name = snapshot?.pairedDevices.first(where: { $0.deviceId == changedDeviceId })?.displayName {
            appendLog("\(actionLabel)：\(name)")
        }

        // Keep local streaming state independent; smoothly align active channels with updated routing.
        if isSessionActive && !isPausedByInterruption {
            if let nextSendTarget = sendTargetDevices.first(where: { $0.deviceId == selectedTargetDeviceId })?.deviceId
                ?? sendTargetDevices.first?.deviceId {
                if micEnabled && snapshot?.streaming.targetDeviceId != nextSendTarget {
                    startMicChannelIfPermitted(to: nextSendTarget)
                }
                if isVideoStreaming {
                    startVideoChannel(to: nextSendTarget)
                }
            } else {
                if isMicCapturing {
                    stopMicChannelOnly()
                }
                if isVideoStreaming {
                    stopVideoChannelOnly()
                }
            }

            if let bridge {
                let wantPlayback = playbackEnabled && !receiveSourceDeviceIds.isEmpty
                bridge.setPlaybackEnabled(wantPlayback)
                syncPlaybackEngineAsync(wantEnabled: wantPlayback, bridge: bridge)
            }
        }
    }

    func selectTargetDevice(_ deviceId: String) {
        triggerHaptic(.light)
        sendTargetDeviceIds.insert(deviceId)
        receiveSourceDeviceIds.insert(deviceId)
        enabledRemoteServiceIds = sendTargetDeviceIds.union(receiveSourceDeviceIds)
        persistEnabledRemoteServices()
        selectedTargetDeviceId = deviceId
        UserDefaults.standard.set(deviceId, forKey: DefaultsKey.selectedTarget)
        if let name = snapshot?.pairedDevices.first(where: { $0.deviceId == deviceId })?.displayName {
            appendLog("已设为主远端服务：\(name)")
        }
        if isSessionActive && !isPausedByInterruption {
            if micEnabled && snapshot?.streaming.targetDeviceId != deviceId {
                startMicChannelIfPermitted(to: deviceId)
            }
            if isVideoStreaming {
                startVideoChannel(to: deviceId)
            }
        }
    }

    func toggleMainStreaming() {
        triggerHaptic(.medium)
        if isSessionActive {
            stopStreamingSession()
            return
        }
        guard let target = selectedTargetDevice else {
            currentTab = .devices
            let hasPaired = !(snapshot?.pairedDevices.isEmpty ?? true)
            bannerError = hasPaired
                ? "请先在「设备」页启用至少一台远端服务，再开始串流"
                : "请先在「设备」页配对一台远端服务，再开始串流"
            return
        }
        startStreamingSession(to: target.deviceId)
    }

    func startStreamingSession(to deviceId: String) {
        guard let bridge else { return }

        bannerError = nil
        powerSavingNotice = nil
        idleSince = nil
        idleCountdownSeconds = nil
        selectedTargetDeviceId = deviceId
        UserDefaults.standard.set(deviceId, forKey: DefaultsKey.selectedTarget)
        pendingResumeTask?.cancel()
        pendingResumeTask = nil
        isSessionActive = true
        UserDefaults.standard.set(true, forKey: DefaultsKey.lastSessionActive)

        // If a cellular/VoIP call or Siri is active right now, defer hardware start cleanly.
        if interruptionMonitor.isYielding {
            isPausedByInterruption = true
            interruptionReason = "当前正在通话或使用其他语音服务，结束后将自动开始串流"
            bridge.setPlaybackEnabled(false)
            appendLog(interruptionReason ?? "正在避让系统通话", isWarning: true)
            pollTick()
            return
        }

        isPausedByInterruption = false
        interruptionReason = nil

        let onlineSendTargetId = primaryOnlineSendTargetId
        let hasSendTarget = onlineSendTargetId != nil
        let hasReceiveSource = !receiveSourceDeviceIds.isEmpty

        // Keep Rust receive gate open (zero CPU, AtomicBool only) so incoming PC audio
        // can wake the CoreAudio output unit on demand the instant packets arrive.
        if playbackEnabled && hasReceiveSource {
            bridge.setPlaybackEnabled(true)
        } else {
            bridge.setPlaybackEnabled(false)
        }

        if let sendTargetId = onlineSendTargetId, videoEnabled {
            startVideoChannel(to: sendTargetId)
        } else {
            stopVideoChannelOnly()
        }

        if let sendTargetId = onlineSendTargetId, micEnabled {
            if audioCaptureMode.usesMicrophone {
                startMicChannelIfPermitted(to: sendTargetId)
            } else {
                stopMicChannelOnly()
            }
            if audioCaptureMode.usesSystemAudio {
                ensureSystemAudioBroadcastRunning(targetId: sendTargetId, promptIfNeeded: true)
            }
        } else {
            stopMicChannelOnly()
            if !needsReplayKitBroadcast && isBroadcastReceiving {
                broadcastBridge.stop(stopRemoteBroadcast: true)
                isBroadcastReceiving = false
            }
            let targetName = snapshot?.pairedDevices.first(where: { $0.deviceId == deviceId })?.displayName ?? deviceId
            if !hasSendTarget && !hasOnlineReceiveSource {
                appendLog("目标设备 \(targetName) 当前离线，已进入零占用等待态，上线后自动连接")
            } else if !(playbackEnabled && hasReceiveSource) && !(videoEnabled && hasSendTarget) {
                appendLog("已进入串流待命（目标：\(targetName)），随时可开启音频/视频/扬声器通道")
            } else {
                appendLog("已开始向 \(targetName) 串流（音频采集未开启）")
            }
            pollTick()
        }

        if needsAudioOutputUnitRunning {
            syncPlaybackEngineAsync(wantEnabled: true, bridge: bridge)
        } else if audioPlayback.isRunning {
            syncPlaybackEngineAsync(wantEnabled: false, bridge: bridge)
        }
    }

    func stopStreamingSession() {
        UserDefaults.standard.set(false, forKey: DefaultsKey.lastSessionActive)
        teardownActiveSession(powerSavingReason: nil)
        appendLog("已停止串流（音频与视频采集通道均已关闭）")
        pollTick()
    }

    var autoStartTargetDisplayName: String {
        if let pinnedId = autoStartTargetDeviceId,
           let matched = snapshot?.pairedDevices.first(where: { $0.deviceId == pinnedId }) {
            return displayName(for: matched)
        }
        return "上次使用的设备"
    }

    func updateAutoStartStreamingOnLaunch(_ enabled: Bool) {
        triggerSwitchHaptic()
        autoStartStreamingOnLaunch = enabled
        UserDefaults.standard.set(enabled, forKey: DefaultsKey.autoStartStreamingOnLaunch)
        appendLog(enabled ? "已开启启动时自动连接并串流" : "已关闭启动时自动串流")
    }

    func updateAutoStartTargetDevice(_ deviceId: String?) {
        triggerHaptic(.light)
        autoStartTargetDeviceId = deviceId
        if let deviceId {
            UserDefaults.standard.set(deviceId, forKey: DefaultsKey.autoStartTargetDeviceId)
            let name = snapshot?.pairedDevices.first(where: { $0.deviceId == deviceId })?.displayName ?? deviceId
            appendLog("启动默认连接设备已设为：\(name)")
        } else {
            UserDefaults.standard.removeObject(forKey: DefaultsKey.autoStartTargetDeviceId)
            appendLog("启动默认连接设备已设为：上次使用的设备")
        }
    }

    func updateRestoreLastSessionStateOnly(_ enabled: Bool) {
        triggerSwitchHaptic()
        restoreLastSessionStateOnly = enabled
        UserDefaults.standard.set(enabled, forKey: DefaultsKey.restoreLastSessionStateOnly)
        appendLog(enabled ? "启动时仅恢复上次未停止的串流" : "每次启动均自动开始串流")
    }

    private func attemptLaunchAutoStartIfNeeded() {
        guard !hasAttemptedLaunchAutoStart else { return }
        hasAttemptedLaunchAutoStart = true
        guard autoStartStreamingOnLaunch else { return }
        if restoreLastSessionStateOnly && !wasSessionActiveOnLastRun {
            appendLog("上次退出前未处于串流状态，启动保持待机")
            return
        }

        let targetId: String?
        if let pinnedId = autoStartTargetDeviceId,
           snapshot?.pairedDevices.contains(where: { $0.deviceId == pinnedId }) == true {
            if !sendTargetDeviceIds.contains(pinnedId) && !receiveSourceDeviceIds.contains(pinnedId) {
                sendTargetDeviceIds.insert(pinnedId)
                receiveSourceDeviceIds.insert(pinnedId)
                enabledRemoteServiceIds = sendTargetDeviceIds.union(receiveSourceDeviceIds)
                persistEnabledRemoteServices()
            }
            targetId = pinnedId
        } else {
            targetId = selectedTargetDevice?.deviceId
        }

        guard let resolvedTargetId = targetId else {
            return
        }

        Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: 250_000_000)
            guard let self, !self.isSessionActive else { return }
            self.startStreamingSession(to: resolvedTargetId)
            self.appendLog("已按启动配置自动连接并恢复上一次串流状态")
        }
    }

    private func enterPowerSavingStandby(reason: String) {
        teardownActiveSession(powerSavingReason: reason)
        appendLog(reason, isWarning: true)
        pollTick()
    }

    private func teardownActiveSession(powerSavingReason: String?) {
        pendingResumeTask?.cancel()
        pendingResumeTask = nil
        isSessionActive = false
        isPausedByInterruption = false
        interruptionReason = nil
        idleSince = nil
        idleCountdownSeconds = nil
        powerSavingNotice = powerSavingReason
        testToneEnabled = false
        systemAudioMixBuffer.setMixedMode(false)
        stopVideoChannelOnly()
        if isBroadcastReceiving {
            broadcastBridge.stop(stopRemoteBroadcast: true)
            isBroadcastReceiving = false
        }
        let playbackRunning = audioPlayback.isRunning
        micCapture.stop(deactivateSession: !playbackRunning)
        isMicCapturing = false
        captureDiagnostics = .idle
        bridge?.stopMicStream()
        bridge?.setPlaybackEnabled(false)
        if let bridge, playbackRunning || isPlaybackTransitioning || desiredPlaybackRunning {
            syncPlaybackEngineAsync(wantEnabled: false, bridge: bridge)
        }
        refreshActiveOutputRoute()
    }

    func dismissPowerSavingNotice() {
        powerSavingNotice = nil
    }

    func updateIdleAutoStopPreset(_ preset: IdleAutoStopPreset) {
        guard preset != idleAutoStopPreset else { return }
        triggerSegmentedHaptic()
        idleAutoStopPreset = preset
        UserDefaults.standard.set(preset.rawValue, forKey: DefaultsKey.idleAutoStopMinutes)
        if preset == .never {
            idleSince = nil
            idleCountdownSeconds = nil
        }
        appendLog("闲置自动省电已设为：\(preset.label)")
    }

    func updateMaxReconnectAttempts(_ preset: MaxReconnectAttemptsPreset) {
        guard preset != maxReconnectAttempts else { return }
        triggerSegmentedHaptic()
        maxReconnectAttempts = preset
        UserDefaults.standard.set(preset.rawValue, forKey: DefaultsKey.maxReconnectAttempts)
        appendLog("断线最大重连次数已设为：\(preset.label)")
    }

    func updateAutoResumeAfterInterruption(_ enabled: Bool) {
        triggerSwitchHaptic()
        autoResumeAfterInterruption = enabled
        UserDefaults.standard.set(enabled, forKey: DefaultsKey.autoResumeAfterInterruption)
        appendLog(enabled ? "已开启通话/语音结束后自动恢复串流" : "已关闭通话/语音结束后自动恢复串流")
    }

    private func handleInterruptionBegan(reason: String) {
        pendingResumeTask?.cancel()
        pendingResumeTask = nil
        guard isSessionActive else { return }
        if isPausedByInterruption {
            interruptionReason = reason
            return
        }

        isPausedByInterruption = true
        interruptionReason = reason
        testToneEnabled = false
        stopVideoChannelOnly()

        let playbackRunning = audioPlayback.isRunning
        micCapture.stop(deactivateSession: !playbackRunning)
        isMicCapturing = false
        captureDiagnostics = .idle
        bridge?.stopMicStream()
        bridge?.setPlaybackEnabled(false)
        if let bridge, playbackRunning || isPlaybackTransitioning || desiredPlaybackRunning {
            syncPlaybackEngineAsync(wantEnabled: false, bridge: bridge)
        }
        refreshActiveOutputRoute()
        appendLog(reason, isWarning: true)
        pollTick()
    }

    private func handleInterruptionEnded() {
        guard isSessionActive && isPausedByInterruption else {
            isPausedByInterruption = false
            interruptionReason = nil
            return
        }

        guard autoResumeAfterInterruption else {
            isPausedByInterruption = false
            interruptionReason = nil
            stopStreamingSession()
            appendLog("通话或语音服务已结束（未开启自动恢复，保持停止）")
            return
        }

        pendingResumeTask?.cancel()
        pendingResumeTask = Task { [weak self] in
            // Allow iOS telephony / Bluetooth HFP teardown to finish before reactivating RemoteIO.
            try? await Task.sleep(nanoseconds: 650_000_000)
            guard !Task.isCancelled, let self else { return }
            guard self.isSessionActive && self.isPausedByInterruption && !self.interruptionMonitor.isYielding else {
                return
            }
            self.resumeFromInterruption()
        }
    }

    private func resumeFromInterruption() {
        guard let targetId = selectedTargetDevice?.deviceId, let bridge else {
            stopStreamingSession()
            return
        }
        isPausedByInterruption = false
        interruptionReason = nil

        if playbackEnabled {
            bridge.setPlaybackEnabled(true)
            syncPlaybackEngineAsync(wantEnabled: true, bridge: bridge, forceRestart: true)
        }
        if videoEnabled {
            startVideoChannel(to: targetId)
        }
        if micEnabled {
            startMicChannelIfPermitted(to: targetId)
        }
        appendLog("通话或语音服务已结束，已自动恢复串流")
        pollTick()
    }

    private func handleMediaServicesReset() {
        guard isSessionActive && !isPausedByInterruption,
              let targetId = selectedTargetDevice?.deviceId,
              let bridge else {
            return
        }
        if playbackEnabled {
            bridge.setPlaybackEnabled(true)
            syncPlaybackEngineAsync(wantEnabled: true, bridge: bridge, forceRestart: true)
        }
        if micEnabled {
            startMicChannelIfPermitted(to: targetId)
        }
        appendLog("系统音频服务已重置，已自动重建音频通道", isWarning: true)
    }

    func refreshDiscovery() {
        guard let snapshot else { return }
        triggerHaptic(.light)
        bannerError = nil
        isRefreshingDiscovery = true
        bonjour.refreshBrowse(serviceType: snapshot.bonjourServiceType)
        appendLog("已刷新 Bonjour 局域网设备扫描")
        Task {
            try? await Task.sleep(nanoseconds: 650_000_000)
            isRefreshingDiscovery = false
        }
    }

    func beginPairing(deviceId: String) {
        guard let bridge else { return }
        triggerHaptic(.light)
        bannerError = nil
        do {
            try bridge.beginPairing(deviceId: deviceId)
            appendLog("已向局域网设备发起 6 位验证码配对")
            pollTick()
        } catch {
            bannerError = snapshot?.lastError ?? error.localizedDescription
            appendLog("发起配对失败：\(bannerError ?? "")", isWarning: true)
        }
    }

    func beginQrPairing(rawPayload: String) {
        triggerHaptic(.medium)
        guard let address = Self.parsePairingAddress(fromQrPayload: rawPayload) else {
            bannerError = "无法识别该二维码中的 AirRelay 设备地址"
            appendLog("扫码配对失败：无法解析二维码内容", isWarning: true)
            return
        }
        appendLog("已通过二维码识别设备地址：\(address)")
        beginManualPairing(address: address)
    }

    private static func parsePairingAddress(fromQrPayload raw: String) -> String? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }

        // 1. JSON payload: {"address":"192.168.1.10:8899"} or {"host"/"ip":"192.168.1.10","port":8899}
        if trimmed.hasPrefix("{"), let data = trimmed.data(using: .utf8),
           let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] {
            if let addr = obj["address"] as? String, !addr.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                return normalizeHostPort(addr)
            }
            let host = (obj["host"] as? String) ?? (obj["ip"] as? String)
            if let host, !host.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                let portInt = (obj["port"] as? Int) ?? Int((obj["port"] as? String) ?? "") ?? 8899
                return "\(host.trimmingCharacters(in: .whitespacesAndNewlines)):\(portInt)"
            }
        }

        // 2. URI payload: airrelay://pair?host=192.168.1.10&port=8899 or airrelay://192.168.1.10:8899
        if let components = URLComponents(string: trimmed),
           let scheme = components.scheme?.lowercased(),
           scheme == "airrelay" || scheme == "http" || scheme == "https" {
            let queryItems = components.queryItems ?? []
            if let addr = queryItems.first(where: { $0.name == "address" || $0.name == "addr" })?.value,
               !addr.isEmpty {
                return normalizeHostPort(addr)
            }
            if let host = queryItems.first(where: { $0.name == "host" || $0.name == "ip" })?.value,
               !host.isEmpty {
                let port = queryItems.first(where: { $0.name == "port" })?.value ?? "8899"
                return "\(host):\(port)"
            }
            if let host = components.host, !host.isEmpty, host.lowercased() != "pair" {
                let port = components.port ?? 8899
                return "\(host):\(port)"
            }
        }

        // 3. Direct host:port or plain IPv4
        return normalizeHostPort(trimmed)
    }

    private static func normalizeHostPort(_ raw: String) -> String? {
        let cleaned = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleaned.isEmpty, !cleaned.contains(" ") else { return nil }
        if cleaned.contains(":") {
            let parts = cleaned.split(separator: ":", maxSplits: 1).map(String.init)
            guard parts.count == 2, !parts[0].isEmpty, UInt16(parts[1]) != nil else { return nil }
            return "\(parts[0]):\(parts[1])"
        }
        // Validate basic IPv4 / hostname characters
        let validSet = CharacterSet(charactersIn: "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ.-")
        guard cleaned.unicodeScalars.allSatisfy({ validSet.contains($0) }), cleaned.contains(".") else {
            return nil
        }
        return "\(cleaned):8899"
    }

    func beginManualPairing(address: String) {
        guard let bridge else { return }
        triggerHaptic(.light)
        bannerError = nil
        do {
            try bridge.beginManualPairing(address: address)
            appendLog("已向手动地址 \(address) 发起配对请求")
            pollTick()
        } catch {
            pollTick()
            bannerError = snapshot?.lastError ?? error.localizedDescription
            appendLog("手动配对失败：\(bannerError ?? "")", isWarning: true)
        }
    }

    func confirmPairing() {
        guard let bridge else { return }
        triggerHaptic(.medium)
        bannerError = nil
        do {
            try bridge.confirmPairing()
            appendLog("本机已确认配对验证码")
            pollTick()
        } catch {
            pollTick()
            bannerError = snapshot?.lastError ?? error.localizedDescription
        }
    }

    func rejectPairing() {
        triggerHaptic(.light)
        bridge?.rejectPairing()
        appendLog("已拒绝并取消当前配对")
        pollTick()
    }

    func revokePairing(deviceId: String) {
        guard let bridge else { return }
        triggerHaptic(.medium)
        bannerError = nil
        let targetName = snapshot?.pairedDevices.first(where: { $0.deviceId == deviceId })?.displayName ?? deviceId
        if isSessionActive && (selectedTargetDeviceId == deviceId || snapshot?.streaming.targetDeviceId == deviceId) {
            stopStreamingSession()
        }
        do {
            try bridge.revokePairing(deviceId: deviceId)
            appendLog("已取消与 \(targetName) 的配对")
            pollTick()
        } catch {
            bannerError = error.localizedDescription
        }
    }

    func updateBitrate(_ preset: AudioBitratePreset) {
        guard preset != selectedBitrate else { return }
        triggerSegmentedHaptic()
        applyBitratePreset(preset)
    }

    func updateHiRes24BitEnabled(_ enabled: Bool) {
        triggerSwitchHaptic()
        applyBitratePreset(enabled ? .hiresPcm24 : .losslessPcm)
    }

    private func applyBitratePreset(_ preset: AudioBitratePreset) {
        selectedBitrate = preset
        UserDefaults.standard.set(Int(preset.rawValue), forKey: DefaultsKey.selectedBitrate)
        bridge?.setBitrateKbps(preset.rawValue)
        appendLog("音频编码已设为：\(preset.label)")
        pollTick()
    }

    private var desiredAudioSessionProfile: AudioSessionProfile {
        (isMicCapturing || outputRoutePreference == .receiver)
            ? .duplexPlayAndRecord
            : .mediaPlayback
    }

    func updateOutputRoutePreference(_ preference: AudioOutputRoutePreference) {
        triggerHaptic(.light)
        outputRoutePreference = preference
        UserDefaults.standard.set(preference.rawValue, forKey: DefaultsKey.outputRoutePreference)
        let pref = preference
        let targetProfile = desiredAudioSessionProfile

        if audioPlayback.isRunning, let bridge {
            let currentCategory = AVAudioSession.sharedInstance().category
            let needsCategorySwitch =
                (targetProfile == .mediaPlayback && currentCategory != .playback)
                || (targetProfile == .duplexPlayAndRecord && currentCategory != .playAndRecord)
            if needsCategorySwitch {
                syncPlaybackEngineAsync(wantEnabled: true, bridge: bridge, forceRestart: true)
                appendLog("输出路由策略已切换为：\(pref.title)（自动切换音频会话）")
                return
            }
        }

        audioControlQueue.async { [weak self] in
            if targetProfile == .duplexPlayAndRecord {
                try? MicrophoneCaptureService.configureAudioSession(
                    profile: .duplexPlayAndRecord,
                    activate: false,
                    outputPreference: nil
                )
                MicrophoneCaptureService.applyOutputRoutePreference(pref, recheckExternalRoute: true)
            } else {
                try? MicrophoneCaptureService.configureAudioSession(
                    profile: .mediaPlayback,
                    activate: false,
                    outputPreference: nil
                )
            }
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.refreshActiveOutputRoute()
                self.appendLog("输出路由策略已切换为：\(pref.title)（当前：\(self.activeOutputDeviceName)）")
            }
        }
    }

    func refreshActiveOutputRoute() {
        let info = MicrophoneCaptureService.currentOutputRouteInfo()
        if activeOutputDeviceName != info.name {
            activeOutputDeviceName = info.name
        }
        if activeOutputDeviceSymbol != info.symbolName {
            activeOutputDeviceSymbol = info.symbolName
        }
        let summary = MicrophoneCaptureService.currentSessionSummary()
        if audioSessionSummary != summary {
            audioSessionSummary = summary
        }
    }

    func updateEncryptedTransport(_ enabled: Bool) {
        triggerSwitchHaptic()
        encryptedTransport = enabled
        UserDefaults.standard.set(enabled, forKey: DefaultsKey.encryptedTransport)
        bridge?.setEncryptedTransport(enabled)
        appendLog(enabled ? "已开启局域网加密传输 (QUIC TLS 1.3)" : "已切换为免加密局域网 UDP 直连")
        pollTick()
    }

    func updateDenoiseLevel(_ preset: DenoiseLevelPreset) {
        triggerSwitchHaptic()
        denoiseLevel = preset
        UserDefaults.standard.set(Int(preset.rawValue), forKey: DefaultsKey.denoiseLevel)
        bridge?.setDenoiseLevel(preset.rawValue)
        appendLog("语音降噪已切换为：\(preset.label)")
    }

    func updateMicEnabled(_ enabled: Bool) {
        triggerSwitchHaptic()
        micEnabled = enabled
        UserDefaults.standard.set(enabled, forKey: DefaultsKey.micEnabled)
        micCapture.setMuted(!enabled)

        guard isSessionActive && !isPausedByInterruption else {
            if !enabled && isMicCapturing {
                stopMicChannelOnly()
            }
            if isPausedByInterruption {
                appendLog(enabled ? "音频采集已启用（通话避让结束后自动生效）" : "音频采集已关闭")
            } else {
                appendLog(enabled ? "音频采集已启用（开始串流后生效）" : "音频采集已关闭")
            }
            return
        }

        if !enabled {
            stopMicChannelOnly()
            if !needsReplayKitBroadcast {
                broadcastBridge.stop(stopRemoteBroadcast: isBroadcastReceiving)
                isBroadcastReceiving = false
                if let bridge, !needsAudioOutputUnitRunning && audioPlayback.isRunning {
                    syncPlaybackEngineAsync(wantEnabled: false, bridge: bridge)
                }
            }
            syncBroadcastAudioForwardingFlag()
            syncOutboundAudioTransportIfNeeded(targetId: selectedTargetDevice?.deviceId)
            appendLog("已关闭音频采集（串流保持开启，随时可重新启用）")
            return
        }

        if let targetId = primaryOnlineSendTargetId {
            if audioCaptureMode.usesMicrophone {
                startMicChannelIfPermitted(to: targetId)
            }
            if audioCaptureMode.usesSystemAudio {
                ensureSystemAudioBroadcastRunning(targetId: targetId, promptIfNeeded: true)
            }
        } else {
            appendLog("音频采集已就绪，将在目标设备上线后自动启动")
        }
    }

    func updateAudioCaptureMode(_ mode: AudioCaptureMode) {
        guard mode != audioCaptureMode else { return }
        triggerSegmentedHaptic()
        audioCaptureMode = mode
        UserDefaults.standard.set(mode.rawValue, forKey: DefaultsKey.audioCaptureMode)

        guard isSessionActive && !isPausedByInterruption && micEnabled,
              let targetId = selectedTargetDevice?.deviceId else {
            syncBroadcastAudioForwardingFlag()
            appendLog("音频采集源已切换为：\(mode.title)")
            return
        }

        if mode.usesMicrophone {
            if !isMicCapturing {
                startMicChannelIfPermitted(to: targetId)
            }
        } else if isMicCapturing {
            stopMicChannelOnly()
        }

        if mode.usesSystemAudio {
            ensureSystemAudioBroadcastRunning(targetId: targetId, promptIfNeeded: true)
        } else if !needsReplayKitBroadcast {
            broadcastBridge.stop(stopRemoteBroadcast: isBroadcastReceiving)
            isBroadcastReceiving = false
            if let bridge, !needsAudioOutputUnitRunning && audioPlayback.isRunning {
                syncPlaybackEngineAsync(wantEnabled: false, bridge: bridge)
            }
        }

        syncBroadcastAudioForwardingFlag()
        syncOutboundAudioTransportIfNeeded(targetId: targetId)
        appendLog("音频采集源已切换为：\(mode.title)")
    }

    private func ensureSystemAudioBroadcastRunning(targetId: String, promptIfNeeded: Bool) {
        broadcastBridge.start()
        syncOutboundAudioTransportIfNeeded(targetId: targetId)
        syncBroadcastAudioForwardingFlag()
        if let bridge, needsAudioOutputUnitRunning && !audioPlayback.isRunning {
            syncPlaybackEngineAsync(wantEnabled: true, bridge: bridge)
        }
        if promptIfNeeded && !isBroadcastReceiving {
            triggerSystemBroadcastSheet()
        }
    }

    func updateMicGainPercent(_ value: Double) {
        let clamped = max(0.0, min(value, 150.0))
        let previous = micGainPercent
        micGainPercent = clamped
        hapticEngine.playSliderTick(
            enabled: hapticsEnabled,
            previous: previous,
            current: clamped,
            step: 5.0,
            detents: [0.0, 100.0, 150.0]
        )
        UserDefaults.standard.set(clamped, forKey: DefaultsKey.micGainPercent)
        micCapture.setInputGain(Float(clamped / 100.0))
    }

    func refreshInputDevices(configureSessionIfNeeded: Bool = false) {
        let latest = micCapture.availableInputDevices(configureSessionIfNeeded: configureSessionIfNeeded)
        if availableInputDevices != latest {
            availableInputDevices = latest
        }
        if let activeId = micCapture.currentInputDeviceID(),
           latest.contains(where: { $0.id == activeId }) {
            if selectedInputDeviceId != activeId {
                selectedInputDeviceId = activeId
            }
        } else if selectedInputDeviceId == nil || !latest.contains(where: { $0.id == selectedInputDeviceId }) {
            selectedInputDeviceId = latest.first?.id
        }
        pushInputDevicesToCore()
    }

    private func pushInputDevicesToCore() {
        let payloads = availableInputDevices.enumerated().map { idx, opt in
            IosRemoteInputDevicePayload(
                id: opt.id,
                name: opt.name,
                isDefault: idx == 0
            )
        }
        bridge?.setInputDevices(payloads, selectedId: selectedInputDeviceId)
    }

    func selectInputDevice(_ option: AudioInputDeviceOption) {
        triggerHaptic(.light)
        bannerError = nil
        do {
            try micCapture.selectInputDevice(option)
            selectedInputDeviceId = option.id
            UserDefaults.standard.set(option.id, forKey: DefaultsKey.selectedInputDevice)
            appendLog("已切换输入麦克风：\(option.name)")
            if isMicCapturing, let bridge {
                micCapture.stop(deactivateSession: false)
                try micCapture.start(outputPreference: outputRoutePreference) { samplesPtr, sampleCount in
                    bridge.pushInterleavedAudio(samples: samplesPtr, sampleCount: sampleCount)
                }
            }
            refreshInputDevices(configureSessionIfNeeded: false)
        } catch {
            bannerError = error.localizedDescription
            appendLog("切换麦克风失败：\(error.localizedDescription)", isWarning: true)
        }
    }

    func updatePlaybackEnabled(_ enabled: Bool) {
        triggerSwitchHaptic()
        playbackEnabled = enabled
        UserDefaults.standard.set(enabled, forKey: DefaultsKey.playbackEnabled)

        guard isSessionActive && !isPausedByInterruption else {
            bridge?.setPlaybackEnabled(false)
            if isPausedByInterruption {
                appendLog(enabled ? "接收电脑音频已启用（通话避让结束后自动生效）" : "接收电脑音频已关闭")
            } else {
                appendLog(enabled ? "接收电脑音频已启用（开始串流后生效）" : "接收电脑音频已关闭")
            }
            return
        }

        if enabled {
            bridge?.setPlaybackEnabled(!receiveSourceDeviceIds.isEmpty)
            if let bridge, needsAudioOutputUnitRunning {
                syncPlaybackEngineAsync(wantEnabled: true, bridge: bridge)
            }
            appendLog(
                needsAudioOutputUnitRunning
                    ? "正在开启接收电脑音频播放..."
                    : "接收电脑音频已就绪，收到远端音频流后自动唤醒扬声器"
            )
        } else {
            bridge?.setPlaybackEnabled(false)
            if let bridge, !needsAudioOutputUnitRunning {
                syncPlaybackEngineAsync(wantEnabled: false, bridge: bridge)
            }
            appendLog("已关闭接收电脑音频（串流保持开启，随时可重新启用）")
        }
    }

    func updatePlaybackMuted(_ muted: Bool) {
        triggerHaptic(.light)
        playbackMuted = muted
        UserDefaults.standard.set(muted, forKey: DefaultsKey.playbackMuted)
        bridge?.setPlaybackMuted(muted)
        appendLog(muted ? "电脑接收音频已静音" : "电脑接收音频已取消静音")
        pollTick()
    }

    func updatePlaybackGainPercent(_ value: Double) {
        let clamped = max(0.0, min(value, 200.0))
        let previous = playbackGainPercent
        playbackGainPercent = clamped
        hapticEngine.playSliderTick(
            enabled: hapticsEnabled,
            previous: previous,
            current: clamped,
            step: 5.0,
            detents: [0.0, 100.0, 200.0]
        )
        UserDefaults.standard.set(clamped, forKey: DefaultsKey.playbackGainPercent)
        bridge?.setPlaybackGain(Float(clamped / 100.0))
    }

    nonisolated private static func makePlaybackPullHandler(
        bridge: AirRelayCoreBridge
    ) -> AudioReceivePlaybackPort.PullSamplesHandler {
        { outPtr, maxSamples in
            bridge.pullInterleavedAudio(into: outPtr, maxSamples: maxSamples)
        }
    }

    /// Re-binds the active PC audio output unit when switching between full-power `.playback`
    /// stereo media mode and `.playAndRecord` duplex mode so iPhone speaker volume upgrades cleanly.
    private func reconcilePlaybackSessionProfileIfNeeded() {
        guard audioPlayback.isRunning, let bridge else { return }
        let targetProfile = desiredAudioSessionProfile
        let currentCategory = AVAudioSession.sharedInstance().category
        let needsSwitch =
            (targetProfile == .mediaPlayback && currentCategory != .playback)
            || (targetProfile == .duplexPlayAndRecord && currentCategory != .playAndRecord)
        if needsSwitch {
            syncPlaybackEngineAsync(wantEnabled: true, bridge: bridge, forceRestart: true)
        }
    }

    func syncPlaybackEngineAsync(
        wantEnabled: Bool,
        bridge: AirRelayCoreBridge,
        forceRestart: Bool = false
    ) {
        desiredPlaybackRunning = wantEnabled
        if forceRestart && wantEnabled {
            pendingPlaybackRestart = true
        }
        guard !isPlaybackTransitioning else { return }
        isPlaybackTransitioning = true
        pendingPlaybackRestart = false

        let playback = audioPlayback
        let shouldDeactivate = !isMicCapturing
        let sessionProfile = desiredAudioSessionProfile
        let outputPref = outputRoutePreference
        let pullHandler = Self.makePlaybackPullHandler(bridge: bridge)

        audioControlQueue.async { [weak self] in
            var errorMessage: String?
            var elapsedMs = 0
            if wantEnabled {
                let startTs = CFAbsoluteTimeGetCurrent()
                do {
                    try playback.start(
                        sessionProfile: sessionProfile,
                        outputPreference: outputPref,
                        pullSamples: pullHandler
                    )
                    elapsedMs = Int((CFAbsoluteTimeGetCurrent() - startTs) * 1000.0)
                } catch {
                    errorMessage = error.localizedDescription
                }
            } else {
                playback.stop(deactivateSession: shouldDeactivate)
            }

            Task { @MainActor [weak self] in
                guard let self else { return }
                self.isPlaybackTransitioning = false
                self.refreshActiveOutputRoute()
                if let errorMessage {
                    self.bannerError = errorMessage
                    if self.playbackEnabled {
                        self.playbackEnabled = false
                        UserDefaults.standard.set(false, forKey: DefaultsKey.playbackEnabled)
                    }
                    bridge.setPlaybackEnabled(false)
                    self.appendLog("启动音频输出单元失败：\(errorMessage)", isWarning: true)
                } else if wantEnabled {
                    let modeTag = sessionProfile == .mediaPlayback ? "全功率立体声" : "双向低延迟"
                    if self.playbackEnabled {
                        self.appendLog("PC 音频播放已就绪（\(modeTag) · \(self.activeOutputDeviceName)，耗时 \(elapsedMs) ms）")
                    } else {
                        self.appendLog("后台音频保活已启动（\(modeTag) 静音混音，防止切后台挂起）")
                    }
                } else {
                    self.appendLog("音频输出单元已停止")
                }

                // Reconcile if user toggled or switched session profile while the previous transition was in flight.
                if errorMessage == nil {
                    if self.desiredPlaybackRunning != playback.isRunning {
                        self.syncPlaybackEngineAsync(wantEnabled: self.desiredPlaybackRunning, bridge: bridge)
                    } else if self.pendingPlaybackRestart && self.desiredPlaybackRunning {
                        self.syncPlaybackEngineAsync(wantEnabled: true, bridge: bridge, forceRestart: true)
                    }
                }
                self.pollTick()
            }
        }
    }

    private func installGlobalRouteObserver() {
        routeObserver = NotificationCenter.default.addObserver(
            forName: AVAudioSession.routeChangeNotification,
            object: AVAudioSession.sharedInstance(),
            queue: .main
        ) { [weak self] notification in
            let reasonRaw = notification.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt ?? 0
            Task { @MainActor in
                guard let self else { return }
                self.routeChangeCount &+= 1
                // Never call setCategory inside routeChangeNotification (prevents infinite feedback loop).
                // Apply idempotent speaker override only if system fell back to quiet earpiece in autoSpeaker mode.
                if self.outputRoutePreference == .autoSpeaker {
                    MicrophoneCaptureService.applyOutputRoutePreference(.autoSpeaker)
                }
                self.refreshInputDevices(configureSessionIfNeeded: false)
                self.refreshActiveOutputRoute()
                if self.routeChangeCount <= 5 || self.routeChangeCount.isMultiple(of: 10) {
                    self.appendLog("音频路由变更 #\(self.routeChangeCount) → 输出：\(self.activeOutputDeviceName) (reason=\(reasonRaw))")
                }
            }
        }
    }

    func updateHapticsEnabled(_ enabled: Bool) {
        hapticsEnabled = enabled
        UserDefaults.standard.set(enabled, forKey: DefaultsKey.hapticsEnabled)
        if enabled {
            triggerSwitchHaptic()
        }
    }

    func updateAppearanceMode(_ mode: AppAppearanceMode) {
        guard mode != appearanceMode else { return }
        triggerSegmentedHaptic()
        appearanceMode = mode
        UserDefaults.standard.set(mode.rawValue, forKey: DefaultsKey.appearanceMode)
    }

    /// Toggles 440 Hz pure sine wave test tone on an active stream to isolate mic vs network/PC.
    func updateTestToneEnabled(_ enabled: Bool) {
        guard let bridge, snapshot?.streaming.active == true else {
            testToneEnabled = false
            return
        }
        triggerSwitchHaptic()
        testToneEnabled = enabled
        if enabled {
            if isMicCapturing {
                micCapture.stop(deactivateSession: !audioPlayback.isRunning)
                isMicCapturing = false
                reconcilePlaybackSessionProfileIfNeeded()
            }
            bridge.setTestToneEnabled(true)
            appendLog("已切换为 440Hz 纯音调试源")
        } else {
            bridge.setTestToneEnabled(false)
            if micEnabled {
                do {
                    try micCapture.start(outputPreference: outputRoutePreference) { samplesPtr, sampleCount in
                        bridge.pushInterleavedAudio(samples: samplesPtr, sampleCount: sampleCount)
                    }
                    isMicCapturing = true
                    reconcilePlaybackSessionProfileIfNeeded()
                    refreshActiveOutputRoute()
                    appendLog("已恢复 RemoteIO 硬件麦克风采集")
                } catch {
                    bannerError = error.localizedDescription
                    appendLog("恢复麦克风失败：\(error.localizedDescription)", isWarning: true)
                }
            } else {
                appendLog("已关闭 440Hz 纯音调试源")
            }
        }
        pollTick()
    }

    private func startMicChannelIfPermitted(to deviceId: String) {
        Task {
            let granted = await ensureMicrophonePermission()
            guard isSessionActive && !isPausedByInterruption && micEnabled else { return }
            guard granted else {
                bannerError = "未获得麦克风权限，请在“设置 → 隐私与安全性 → 麦克风”中允许 AirRelay"
                appendLog("麦克风权限未授权，无法采集麦克风", isWarning: true)
                if !playbackEnabled {
                    stopStreamingSession()
                }
                return
            }
            startMicChannelAuthorized(to: deviceId)
        }
    }

    private func startMicChannelAuthorized(to deviceId: String) {
        guard let bridge, isSessionActive && !isPausedByInterruption && micEnabled else { return }
        bannerError = nil

        do {
            try bridge.startMicStream(deviceId: deviceId)
            micCapture.setInputGain(Float(micGainPercent / 100.0))
            micCapture.setMuted(false)
            let mixBuf = systemAudioMixBuffer
            try micCapture.start(outputPreference: outputRoutePreference) { samplesPtr, sampleCount in
                mixBuf.mixWithMicIfNeeded(micSamples: samplesPtr, sampleCount: sampleCount) { outPtr, outCount in
                    bridge.pushInterleavedAudio(samples: outPtr, sampleCount: outCount)
                }
            }
            isMicCapturing = true
            syncBroadcastAudioForwardingFlag()
            reconcilePlaybackSessionProfileIfNeeded()
            refreshActiveOutputRoute()
            let mode = encryptedTransport ? "QUIC 加密" : "局域网 UDP 直连"
            let targetName = snapshot?.pairedDevices.first(where: { $0.deviceId == deviceId })?.displayName ?? deviceId
            appendLog("已开始向 \(targetName) 串流麦克风（\(mode) · \(selectedBitrate.label)）")
            pollTick()
        } catch {
            micCapture.stop(deactivateSession: !audioPlayback.isRunning)
            isMicCapturing = false
            reconcilePlaybackSessionProfileIfNeeded()
            bridge.stopMicStream()
            if !playbackEnabled {
                isSessionActive = false
            }
            pollTick()
            bannerError = error.localizedDescription
            appendLog("启动麦克风串流失败：\(error.localizedDescription)", isWarning: true)
        }
    }

    private func stopMicChannelOnly() {
        testToneEnabled = false
        micCapture.stop(deactivateSession: !audioPlayback.isRunning)
        isMicCapturing = false
        captureDiagnostics = .idle
        syncBroadcastAudioForwardingFlag()
        syncOutboundAudioTransportIfNeeded(targetId: selectedTargetDevice?.deviceId)
        reconcilePlaybackSessionProfileIfNeeded()
        refreshActiveOutputRoute()
        pollTick()
    }

    func clearEventLogs() {
        eventLogs.removeAll()
    }

    /// Resets accumulated diagnostic counters (audio callbacks, overflows, route changes, logs)
    /// without interrupting active audio/video streaming so calibration measurements start fresh.
    func resetDiagnostics() {
        triggerHaptic(.light)
        bridge?.resetDiagnostics()
        audioPlayback.resetDiagnostics()
        micCapture.resetDiagnostics()
        routeChangeCount = 0
        lastPollDurationMs = 0
        captureDiagnostics = micCapture.diagnosticsSnapshot()
        playbackDiagnostics = audioPlayback.diagnosticsSnapshot()
        eventLogs.removeAll()
        appendLog("已重置实时诊断计数")
        pollTick()
    }

    func updateDiagnosticLoggingEnabled(_ enabled: Bool) {
        triggerSwitchHaptic()
        diagnosticLoggingEnabled = enabled
        UserDefaults.standard.set(enabled, forKey: DefaultsKey.diagnosticLoggingEnabled)
        if enabled {
            appendLog("已开启实时诊断日志记录")
        } else {
            eventLogs.removeAll()
        }
    }

    func notifyTabSelected() {
        triggerHaptic(.light)
    }

    func dismissBannerError() {
        bannerError = nil
    }

    func openSystemSettings() {
        guard let url = URL(string: UIApplication.openSettingsURLString) else { return }
        UIApplication.shared.open(url)
    }

    func copyDiagnosticsReport() {
        triggerHaptic(.light)
        let s = snapshot?.streaming ?? .empty
        let r = snapshot?.receiving ?? .empty
        let cap = isMicCapturing ? micCapture.diagnosticsSnapshot() : .idle
        let pb = audioPlayback.diagnosticsSnapshot()
        let report = """
        AirRelay iOS Diagnostics
        Device: \(snapshot?.localDeviceName ?? "—") (\(snapshot?.localDeviceId ?? "—"))
        Port: \(snapshot?.servicePort ?? 0) | PlainUDP: \((snapshot?.servicePort ?? 8899) + 1000) | Bonjour: \(bonjourPublishing)
        Target: \(s.targetDeviceName ?? "—") (\(s.targetAddress ?? "—"))
        Status: \(s.statusLabel) | Encrypted: \(s.encryptedTransport) | TestTone: \(s.testToneEnabled)
        Codec: \(s.codec ?? "—") | TargetBitrate: \(s.bitrateKbps) kbps | Measured: \(s.measuredBitrateBps.map { AudioBitratePreset.formatMeasuredBitrate($0) } ?? "—")
        PacketsSent: \(s.packetsSent) | PushedFrames: \(s.pushedFrames) | DroppedTxFrames: \(s.droppedTxFrames)
        Levels L/R: \(String(format: "%.3f / %.3f", s.levelL, s.levelR)) | MicInput: \(selectedInputDeviceName) | Gain: \(Int(micGainPercent))% | Muted: \(!micEnabled)
        Capture: \(cap.backend) | HW \(Int(cap.hardwareSampleRateHz)) Hz / \(String(format: "%.2f", cap.hardwareBufferMs)) ms
        CaptureCB: \(cap.callbackCount) | LastFrames: \(cap.lastFrameCount) | AvgInterval: \(String(format: "%.2f", cap.avgCallbackIntervalMs)) ms | RenderErr: \(cap.renderErrors)
        Playback: enabled=\(r.enabled) active=\(r.active) running=\(pb.running) startMs=\(pb.startDurationMs) output=\(activeOutputDeviceName) (\(outputRoutePreference.title))
        AudioSession: \(MicrophoneCaptureService.currentSessionSummary())
        Interruption: paused=\(isPausedByInterruption) yielding=\(interruptionMonitor.isYielding) autoResume=\(autoResumeAfterInterruption)
        Latency: oneWayMs=\(effectiveLatencyMs.map(String.init) ?? "—") (tx=\(s.latencyMs.map(String.init) ?? "—") rx=\(r.latencyMs.map(String.init) ?? "—"))
        Video: enabled=\(videoEnabled) mode=\(videoSourceMode.title) active=\(videoTelemetry.active) res=\(videoTelemetry.resolutionLabel) fps=\(videoTelemetry.fps) bitrate=\(AudioBitratePreset.formatMeasuredBitrate(videoTelemetry.bitrateBps)) frames=\(videoTelemetry.framesSent) dropped=\(videoTelemetry.droppedFrames)
        PlaybackCB: \(pb.callbackCount) | NonSilent: \(pb.nonSilentCallbacks) | LastFrames: \(pb.lastFrameCount) | BufMs: \(r.bufferDepthMs) | RxPkts: \(r.packetsReceived) | Overflows: \(r.overflowDrops)
        MainThread: pollMs=\(String(format: "%.2f", lastPollDurationMs)) | routeChanges=\(routeChangeCount)
        """
        UIPasteboard.general.string = report
        copiedDiagnosticsNotice = true
        Task {
            try? await Task.sleep(nanoseconds: 2_000_000_000)
            copiedDiagnosticsNotice = false
        }
    }

    func appendLog(_ message: String, isWarning: Bool = false) {
        guard diagnosticLoggingEnabled else { return }
        let entry = IosEventLogEntry(
            timestamp: Self.timeFormatter.string(from: Date()),
            message: message,
            isWarning: isWarning
        )
        eventLogs.insert(entry, at: 0)
        if eventLogs.count > Self.maxEventLogEntries {
            eventLogs.removeLast(eventLogs.count - Self.maxEventLogEntries)
        }
    }

    func triggerSwitchHaptic() {
        hapticEngine.playSwitchToggle(enabled: hapticsEnabled)
    }

    func triggerSegmentedHaptic() {
        hapticEngine.playSegmentedSelection(enabled: hapticsEnabled)
    }

    func triggerHaptic(_ style: UIImpactFeedbackGenerator.FeedbackStyle) {
        hapticEngine.playImpact(style, enabled: hapticsEnabled)
    }

    private func refreshMicPermissionState() {
        if #available(iOS 17.0, *) {
            switch AVAudioApplication.shared.recordPermission {
            case .granted:
                micPermission = .granted
            case .denied:
                micPermission = .denied
            case .undetermined:
                micPermission = .undetermined
            @unknown default:
                micPermission = .undetermined
            }
        } else {
            switch AVAudioSession.sharedInstance().recordPermission {
            case .granted:
                micPermission = .granted
            case .denied:
                micPermission = .denied
            case .undetermined:
                micPermission = .undetermined
            @unknown default:
                micPermission = .undetermined
            }
        }
    }

    private func startNetworkPathMonitor() {
        networkPathMonitor.pathUpdateHandler = { [weak self] path in
            let ifaceSig = path.availableInterfaces
                .map { "\($0.name):\($0.type)" }
                .sorted()
                .joined(separator: ",")
            let sig = "\(path.status)|\(ifaceSig)"
            Task { @MainActor [weak self] in
                guard let self else { return }
                let previous = self.lastNetworkInterfaceSignature
                self.lastNetworkInterfaceSignature = sig
                guard previous != nil, previous != sig, path.status == .satisfied else {
                    return
                }
                let serviceType = self.snapshot?.bonjourServiceType ?? "_airrelay._udp"
                self.bonjour.refreshBrowse(serviceType: serviceType)
                self.appendLog("检测到网络切换，已刷新局域网发现以自动重连")
            }
        }
        networkPathMonitor.start(queue: networkMonitorQueue)
    }

    private func ensureMicrophonePermission() async -> Bool {
        refreshMicPermissionState()
        switch micPermission {
        case .granted:
            return true
        case .denied:
            return false
        case .undetermined:
            let granted: Bool
            if #available(iOS 17.0, *) {
                granted = await AVAudioApplication.requestRecordPermission()
            } else {
                granted = await withCheckedContinuation { continuation in
                    AVAudioSession.sharedInstance().requestRecordPermission { ok in
                        continuation.resume(returning: ok)
                    }
                }
            }
            refreshMicPermissionState()
            return granted
        }
    }

    private static func pairedDevicesStoragePath() -> String {
        let fm = FileManager.default
        let baseDir = fm.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? fm.temporaryDirectory
        let appDir = baseDir.appendingPathComponent("AirRelay", isDirectory: true)
        try? fm.createDirectory(at: appDir, withIntermediateDirectories: true)
        return appDir.appendingPathComponent("paired_devices.json").path
    }
}

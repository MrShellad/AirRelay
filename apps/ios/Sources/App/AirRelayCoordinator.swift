import AVFoundation
import Foundation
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
/// native Bonjour discovery, and low-latency `RemoteIO` microphone capture.
@MainActor
final class AirRelayCoordinator: ObservableObject {
    @Published var currentTab: AppTab = .stream
    @Published private(set) var snapshot: IosCoreSnapshot?
    @Published private(set) var bonjourPublishing = false
    @Published private(set) var micPermission: MicPermissionState = .undetermined
    @Published private(set) var captureDiagnostics: MicrophoneCaptureDiagnostics = .idle
    @Published private(set) var availableInputDevices: [AudioInputDeviceOption] = []
    @Published private(set) var selectedInputDeviceId: String?
    @Published private(set) var waveformHistory: [Float] = Array(repeating: 0, count: 32)
    @Published private(set) var eventLogs: [IosEventLogEntry] = []

    @Published var selectedTargetDeviceId: String?
    @Published var selectedBitrate: AudioBitratePreset = .opus128
    @Published var encryptedTransport: Bool = false
    @Published var micEnabled: Bool = true
    @Published var micGainPercent: Double = 100.0
    @Published var playbackEnabled: Bool = false
    @Published var playbackMuted: Bool = false
    @Published var playbackGainPercent: Double = 100.0
    @Published var testToneEnabled: Bool = false
    @Published var hapticsEnabled: Bool = true
    @Published var appearanceMode: AppAppearanceMode = .dark
    @Published var bannerError: String?
    @Published var copiedDiagnosticsNotice: Bool = false
    @Published var isRefreshingDiscovery: Bool = false

    private static let encryptedTransportDefaultsKey = "airrelay.encrypted_transport"
    private static let selectedTargetDefaultsKey = "airrelay.selected_target_device_id"
    private static let hapticsDefaultsKey = "airrelay.haptics_enabled"
    private static let appearanceDefaultsKey = "airrelay.appearance_mode"
    private static let maxEventLogEntries = 80

    private static let timeFormatter: DateFormatter = {
        let formatter = DateFormatter()
        formatter.dateFormat = "HH:mm:ss"
        return formatter
    }()

    private var bridge: AirRelayCoreBridge?
    private let bonjour = BonjourDiscoveryService()
    private let micCapture = MicrophoneCaptureService()
    private let audioPlayback: AudioReceivePlaybackPort = AudioPlaybackService()
    private var routeObserver: NSObjectProtocol?
    private var pollTimer: Timer?
    private var isMicCapturing = false
    private var knownDiscoveredIds: Set<String> = []
    private var lastObservedPairingOutcome: String?

    init() {
        let defaults = UserDefaults.standard
        encryptedTransport = defaults.bool(forKey: Self.encryptedTransportDefaultsKey)
        selectedTargetDeviceId = defaults.string(forKey: Self.selectedTargetDefaultsKey)
        if defaults.object(forKey: Self.hapticsDefaultsKey) != nil {
            hapticsEnabled = defaults.bool(forKey: Self.hapticsDefaultsKey)
        }
        if let rawMode = defaults.string(forKey: Self.appearanceDefaultsKey),
           let parsedMode = AppAppearanceMode(rawValue: rawMode) {
            appearanceMode = parsedMode
        }

        refreshMicPermissionState()
        refreshInputDevices()
        installGlobalRouteObserver()
        startEngine()
    }

    deinit {
        if let routeObserver {
            NotificationCenter.default.removeObserver(routeObserver)
        }
        pollTimer?.invalidate()
        audioPlayback.stop(deactivateSession: false)
        micCapture.stop(deactivateSession: false)
        bonjour.stop()
    }

    var selectedInputDeviceName: String {
        if let id = selectedInputDeviceId,
           let matched = availableInputDevices.first(where: { $0.id == id }) {
            return matched.name
        }
        return availableInputDevices.first?.name ?? "默认系统麦克风"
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

    var selectedTargetDevice: IosPairedDevice? {
        guard let paired = snapshot?.pairedDevices, !paired.isEmpty else {
            return nil
        }
        if let selectedId = selectedTargetDeviceId,
           let matched = paired.first(where: { $0.deviceId == selectedId }) {
            return matched
        }
        return paired.first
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
            deviceName: UIDevice.current.name,
            storagePath: storagePath,
            preferredPort: 8899,
            transportHint: "wifi",
            encryptedTransport: encryptedTransport
        )

        do {
            let coreBridge = try AirRelayCoreBridge(config: config)
            self.bridge = coreBridge

            if let initial = coreBridge.pollSnapshot() {
                self.snapshot = initial
                self.selectedBitrate = AudioBitratePreset(rawValue: initial.streaming.bitrateKbps) ?? .opus128
                syncSelectedTarget(from: initial.pairedDevices)
                appendLog("Rust 传输核心就绪，监听端口 \(initial.servicePort)（UDP 免加密端口 \(initial.servicePort + 1000)）")
                startBonjour(with: initial)
            }

            micCapture.setInputGain(Float(micGainPercent / 100.0))
            micCapture.setMuted(!micEnabled)
            micCapture.onInputsChanged = { [weak self] in
                Task { @MainActor in
                    self?.refreshInputDevices()
                }
            }
            micCapture.onInterrupted = { [weak self] reason in
                Task { @MainActor in
                    guard let self else { return }
                    self.stopMicStream()
                    self.bannerError = reason
                    self.appendLog(reason, isWarning: true)
                }
            }

            pollTimer = Timer.scheduledTimer(withTimeInterval: 0.1, repeats: true) { [weak self] _ in
                Task { @MainActor in
                    self?.pollTick()
                }
            }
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
                    self.bannerError = errorMessage
                    self.appendLog(errorMessage, isWarning: true)
                }
            }
        }
        bonjour.start(
            serviceType: initial.bonjourServiceType,
            serviceName: initial.localDeviceName,
            port: initial.servicePort,
            txtRecords: initial.bonjourTxtRecords
        )
    }

    private func pollTick() {
        guard let bridge, let next = bridge.pollSnapshot() else { return }
        snapshot = next

        syncSelectedTarget(from: next.pairedDevices)

        if let preset = AudioBitratePreset(rawValue: next.streaming.bitrateKbps),
           preset != selectedBitrate {
            selectedBitrate = preset
        }

        // Log newly discovered LAN peers once.
        for peer in next.discoveredPeers {
            if knownDiscoveredIds.insert(peer.deviceId).inserted {
                appendLog("mDNS 发现局域网设备：\(peer.deviceName) (\(peer.address))")
            }
        }
        if let outcome = next.lastPairingOutcome, outcome != lastObservedPairingOutcome {
            lastObservedPairingOutcome = outcome
            appendLog(outcome)
        }

        // Release microphone hardware immediately if Rust stopped streaming (e.g. remote unpair).
        if isMicCapturing && !next.streaming.active {
            micCapture.stop(deactivateSession: !audioPlayback.isRunning)
            isMicCapturing = false
            appendLog("远端或本机已终止音频推流")
        }
        if !next.streaming.active && testToneEnabled {
            testToneEnabled = false
        }

        // Sync PC-to-iPhone playback engine when toggled locally or remotely from desktop.
        if next.receiving.enabled != playbackEnabled {
            playbackEnabled = next.receiving.enabled
        }
        if next.receiving.muted != playbackMuted {
            playbackMuted = next.receiving.muted
        }
        syncPlaybackEngine(wantEnabled: next.receiving.enabled, bridge: bridge)

        captureDiagnostics = isMicCapturing ? micCapture.diagnosticsSnapshot() : .idle

        // Push real peak level into rolling 32-bar voiceprint visualizer.
        let livePeak: Float = next.streaming.active
            ? max(next.streaming.levelL, next.streaming.levelR)
            : 0.0
        waveformHistory.removeFirst()
        waveformHistory.append(livePeak)
    }

    private func syncSelectedTarget(from paired: [IosPairedDevice]) {
        if let current = selectedTargetDeviceId,
           paired.contains(where: { $0.deviceId == current }) {
            return
        }
        selectedTargetDeviceId = paired.first?.deviceId
        UserDefaults.standard.set(selectedTargetDeviceId, forKey: Self.selectedTargetDefaultsKey)
    }

    func selectTargetDevice(_ deviceId: String) {
        triggerHaptic(.light)
        selectedTargetDeviceId = deviceId
        UserDefaults.standard.set(deviceId, forKey: Self.selectedTargetDefaultsKey)
        if let name = snapshot?.pairedDevices.first(where: { $0.deviceId == deviceId })?.displayName {
            appendLog("已切换推送目标至：\(name)")
        }
        // If already streaming to another PC, seamlessly switch the stream to the newly selected target.
        if snapshot?.streaming.active == true && snapshot?.streaming.targetDeviceId != deviceId {
            startMicStream(to: deviceId)
        }
    }

    func toggleMainStreaming() {
        triggerHaptic(.medium)
        if snapshot?.streaming.active == true {
            stopMicStream()
            return
        }
        guard let target = selectedTargetDevice else {
            currentTab = .devices
            bannerError = "请先在「设备」页配对一台电脑，再开始推流"
            return
        }
        startMicStream(to: target.deviceId)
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
        if snapshot?.streaming.targetDeviceId == deviceId {
            stopMicStream()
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
        triggerHaptic(.light)
        selectedBitrate = preset
        bridge?.setBitrateKbps(preset.rawValue)
        appendLog("音频编码已设为：\(preset.label)")
        pollTick()
    }

    func updateEncryptedTransport(_ enabled: Bool) {
        triggerHaptic(.light)
        encryptedTransport = enabled
        UserDefaults.standard.set(enabled, forKey: Self.encryptedTransportDefaultsKey)
        bridge?.setEncryptedTransport(enabled)
        appendLog(enabled ? "已开启局域网加密传输 (QUIC TLS 1.3)" : "已切换为免加密局域网 UDP 直连")
        pollTick()
    }

    func updateMicEnabled(_ enabled: Bool) {
        triggerHaptic(.light)
        micEnabled = enabled
        micCapture.setMuted(!enabled)
        appendLog(enabled ? "麦克风采集通道已开启" : "麦克风采集已静音")
    }

    func updateMicGainPercent(_ value: Double) {
        let clamped = max(0.0, min(value, 150.0))
        micGainPercent = clamped
        micCapture.setInputGain(Float(clamped / 100.0))
    }

    func refreshInputDevices() {
        availableInputDevices = micCapture.availableInputDevices()
        if let activeId = micCapture.currentInputDeviceID(),
           availableInputDevices.contains(where: { $0.id == activeId }) {
            selectedInputDeviceId = activeId
        } else if selectedInputDeviceId == nil || !availableInputDevices.contains(where: { $0.id == selectedInputDeviceId }) {
            selectedInputDeviceId = availableInputDevices.first?.id
        }
    }

    func selectInputDevice(_ option: AudioInputDeviceOption) {
        triggerHaptic(.light)
        bannerError = nil
        do {
            try micCapture.selectInputDevice(option)
            selectedInputDeviceId = option.id
            appendLog("已切换输入麦克风：\(option.name)")
            if isMicCapturing, let bridge {
                // Restart RemoteIO cleanly so hardware route & sample rate changes take effect immediately.
                micCapture.stop(deactivateSession: false)
                try micCapture.start { samplesPtr, sampleCount in
                    bridge.pushInterleavedAudio(samples: samplesPtr, sampleCount: sampleCount)
                }
            }
            refreshInputDevices()
        } catch {
            bannerError = error.localizedDescription
            appendLog("切换麦克风失败：\(error.localizedDescription)", isWarning: true)
        }
    }

    func updatePlaybackEnabled(_ enabled: Bool) {
        triggerHaptic(.light)
        playbackEnabled = enabled
        bridge?.setPlaybackEnabled(enabled)
        if let bridge {
            syncPlaybackEngine(wantEnabled: enabled, bridge: bridge)
        }
        appendLog(enabled ? "已开启接收电脑音频播放（扬声器 / 耳机）" : "已关闭接收电脑音频播放")
        pollTick()
    }

    func updatePlaybackMuted(_ muted: Bool) {
        triggerHaptic(.light)
        playbackMuted = muted
        bridge?.setPlaybackMuted(muted)
        appendLog(muted ? "电脑接收音频已静音" : "电脑接收音频已取消静音")
        pollTick()
    }

    func updatePlaybackGainPercent(_ value: Double) {
        let clamped = max(0.0, min(value, 150.0))
        playbackGainPercent = clamped
        bridge?.setPlaybackGain(Float(clamped / 100.0))
    }

    private func syncPlaybackEngine(wantEnabled: Bool, bridge: AirRelayCoreBridge) {
        if wantEnabled && !audioPlayback.isRunning {
            do {
                try audioPlayback.start { outPtr, maxSamples in
                    bridge.pullInterleavedAudio(into: outPtr, maxSamples: maxSamples)
                }
            } catch {
                bannerError = error.localizedDescription
                playbackEnabled = false
                bridge.setPlaybackEnabled(false)
                appendLog("启动 PC 音频播放失败：\(error.localizedDescription)", isWarning: true)
            }
        } else if !wantEnabled && audioPlayback.isRunning {
            audioPlayback.stop(deactivateSession: !isMicCapturing)
        }
    }

    private func installGlobalRouteObserver() {
        routeObserver = NotificationCenter.default.addObserver(
            forName: AVAudioSession.routeChangeNotification,
            object: AVAudioSession.sharedInstance(),
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor in
                self?.refreshInputDevices()
            }
        }
    }

    func updateHapticsEnabled(_ enabled: Bool) {
        hapticsEnabled = enabled
        UserDefaults.standard.set(enabled, forKey: Self.hapticsDefaultsKey)
        if enabled {
            triggerHaptic(.light)
        }
    }

    func updateAppearanceMode(_ mode: AppAppearanceMode) {
        triggerHaptic(.light)
        appearanceMode = mode
        UserDefaults.standard.set(mode.rawValue, forKey: Self.appearanceDefaultsKey)
    }

    /// Toggles 440 Hz pure sine wave test tone on an active stream to isolate mic vs network/PC.
    func updateTestToneEnabled(_ enabled: Bool) {
        guard let bridge, snapshot?.streaming.active == true else {
            testToneEnabled = false
            return
        }
        triggerHaptic(.light)
        testToneEnabled = enabled
        if enabled {
            if isMicCapturing {
                micCapture.stop(deactivateSession: !audioPlayback.isRunning)
                isMicCapturing = false
            }
            bridge.setTestToneEnabled(true)
            appendLog("已切换为 440Hz 纯音调试源")
        } else {
            bridge.setTestToneEnabled(false)
            do {
                try micCapture.start { samplesPtr, sampleCount in
                    bridge.pushInterleavedAudio(samples: samplesPtr, sampleCount: sampleCount)
                }
                isMicCapturing = true
                appendLog("已恢复 RemoteIO 硬件麦克风采集")
            } catch {
                bannerError = error.localizedDescription
                appendLog("恢复麦克风失败：\(error.localizedDescription)", isWarning: true)
            }
        }
        pollTick()
    }

    func startMicStream(to deviceId: String) {
        Task {
            let granted = await ensureMicrophonePermission()
            guard granted else {
                bannerError = "未获得麦克风权限，请在“设置 → 隐私与安全性 → 麦克风”中允许 AirRelay"
                appendLog("麦克风权限未授权，无法开始推流", isWarning: true)
                return
            }
            startMicStreamAuthorized(to: deviceId)
        }
    }

    private func startMicStreamAuthorized(to deviceId: String) {
        guard let bridge else { return }
        bannerError = nil
        selectedTargetDeviceId = deviceId
        UserDefaults.standard.set(deviceId, forKey: Self.selectedTargetDefaultsKey)

        do {
            try bridge.startMicStream(deviceId: deviceId)
            micCapture.setInputGain(Float(micGainPercent / 100.0))
            micCapture.setMuted(!micEnabled)
            try micCapture.start { samplesPtr, sampleCount in
                bridge.pushInterleavedAudio(samples: samplesPtr, sampleCount: sampleCount)
            }
            isMicCapturing = true
            let mode = encryptedTransport ? "QUIC 加密" : "局域网 UDP 直连"
            let targetName = snapshot?.pairedDevices.first(where: { $0.deviceId == deviceId })?.displayName ?? deviceId
            appendLog("开始向 \(targetName) 推流（\(mode) · \(selectedBitrate.label)）")
            pollTick()
        } catch {
            micCapture.stop(deactivateSession: !audioPlayback.isRunning)
            isMicCapturing = false
            bridge.stopMicStream()
            pollTick()
            bannerError = error.localizedDescription
            appendLog("启动推流失败：\(error.localizedDescription)", isWarning: true)
        }
    }

    func stopMicStream() {
        testToneEnabled = false
        micCapture.stop(deactivateSession: !audioPlayback.isRunning)
        isMicCapturing = false
        captureDiagnostics = .idle
        bridge?.stopMicStream()
        appendLog("已停止实时音频推流")
        pollTick()
    }

    func clearEventLogs() {
        eventLogs.removeAll()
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
        let cap = captureDiagnostics
        let report = """
        AirRelay iOS Diagnostics
        Device: \(snapshot?.localDeviceName ?? "—") (\(snapshot?.localDeviceId ?? "—"))
        Port: \(snapshot?.servicePort ?? 0) | PlainUDP: \((snapshot?.servicePort ?? 8899) + 1000) | Bonjour: \(bonjourPublishing)
        Target: \(s.targetDeviceName ?? "—") (\(s.targetAddress ?? "—"))
        Status: \(s.statusLabel) | Encrypted: \(s.encryptedTransport) | TestTone: \(s.testToneEnabled)
        Codec: \(s.codec ?? "—") | TargetBitrate: \(s.bitrateKbps) kbps | Measured: \(s.measuredBitrateBps.map { "\($0 / 1000) kbps" } ?? "—")
        PacketsSent: \(s.packetsSent) | PushedFrames: \(s.pushedFrames) | DroppedTxFrames: \(s.droppedTxFrames)
        Levels L/R: \(String(format: "%.3f / %.3f", s.levelL, s.levelR)) | MicGain: \(Int(micGainPercent))% | MicMuted: \(!micEnabled)
        Capture: \(cap.backend) | HW \(Int(cap.hardwareSampleRateHz)) Hz / \(String(format: "%.2f", cap.hardwareBufferMs)) ms
        Callbacks: \(cap.callbackCount) | LastFrames: \(cap.lastFrameCount) | AvgInterval: \(String(format: "%.2f", cap.avgCallbackIntervalMs)) ms | RenderErr: \(cap.renderErrors)
        """
        UIPasteboard.general.string = report
        copiedDiagnosticsNotice = true
        Task {
            try? await Task.sleep(nanoseconds: 2_000_000_000)
            copiedDiagnosticsNotice = false
        }
    }

    private func appendLog(_ message: String, isWarning: Bool = false) {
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

    private func triggerHaptic(_ style: UIImpactFeedbackGenerator.FeedbackStyle) {
        guard hapticsEnabled else { return }
        let generator = UIImpactFeedbackGenerator(style: style)
        generator.impactOccurred()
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

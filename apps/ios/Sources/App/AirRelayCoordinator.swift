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
/// native Bonjour discovery, low-latency `RemoteIO` mic capture, and PC audio playback.
@MainActor
final class AirRelayCoordinator: ObservableObject {
    @Published var currentTab: AppTab = .stream
    @Published private(set) var snapshot: IosCoreSnapshot?
    @Published private(set) var bonjourPublishing = false
    @Published private(set) var micPermission: MicPermissionState = .undetermined
    @Published private(set) var captureDiagnostics: MicrophoneCaptureDiagnostics = .idle
    @Published private(set) var playbackDiagnostics: AudioPlaybackDiagnostics = .idle
    @Published private(set) var routeChangeCount: UInt64 = 0
    @Published private(set) var lastPollDurationMs: Double = 0
    @Published private(set) var availableInputDevices: [AudioInputDeviceOption] = []
    @Published private(set) var selectedInputDeviceId: String?
    @Published private(set) var activeOutputDeviceName: String = "iPhone 外放扬声器"
    @Published private(set) var activeOutputDeviceSymbol: String = "speaker.wave.3.fill"
    @Published private(set) var audioSessionSummary: String = "—"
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
    @Published var outputRoutePreference: AudioOutputRoutePreference = .autoSpeaker
    @Published var testToneEnabled: Bool = false
    @Published var hapticsEnabled: Bool = true
    @Published var appearanceMode: AppAppearanceMode = .dark
    @Published var bannerError: String?
    @Published var copiedDiagnosticsNotice: Bool = false
    @Published var isRefreshingDiscovery: Bool = false

    private enum DefaultsKey {
        static let encryptedTransport = "airrelay.encrypted_transport"
        static let selectedTarget = "airrelay.selected_target_device_id"
        static let selectedBitrate = "airrelay.selected_bitrate_kbps"
        static let micEnabled = "airrelay.mic_enabled"
        static let micGainPercent = "airrelay.mic_gain_percent"
        static let selectedInputDevice = "airrelay.selected_input_device_id"
        static let playbackEnabled = "airrelay.playback_enabled"
        static let playbackMuted = "airrelay.playback_muted"
        static let playbackGainPercent = "airrelay.playback_gain_percent"
        static let outputRoutePreference = "airrelay.output_route_preference"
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
    private var bridge: AirRelayCoreBridge?
    private let bonjour = BonjourDiscoveryService()
    private let micCapture = MicrophoneCaptureService()
    private let audioPlayback: AudioReceivePlaybackPort = AudioPlaybackService()
    private var routeObserver: NSObjectProtocol?
    private var pollTimer: Timer?
    private var isMicCapturing = false
    private var isPlaybackTransitioning = false
    private var desiredPlaybackRunning = false
    private var pendingPlaybackRestart = false
    private var knownDiscoveredIds: Set<String> = []
    private var lastObservedPairingOutcome: String?

    init() {
        loadPersistedPreferences()
        refreshMicPermissionState()
        refreshInputDevices(configureSessionIfNeeded: true)
        restoreSelectedInputDevice()
        MicrophoneCaptureService.applyOutputRoutePreference(outputRoutePreference)
        refreshActiveOutputRoute()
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

    private func loadPersistedPreferences() {
        let defaults = UserDefaults.standard
        encryptedTransport = defaults.bool(forKey: DefaultsKey.encryptedTransport)
        selectedTargetDeviceId = defaults.string(forKey: DefaultsKey.selectedTarget)
        selectedInputDeviceId = defaults.string(forKey: DefaultsKey.selectedInputDevice)

        if defaults.object(forKey: DefaultsKey.selectedBitrate) != nil {
            let raw = UInt16(clamping: defaults.integer(forKey: DefaultsKey.selectedBitrate))
            selectedBitrate = AudioBitratePreset(rawValue: raw) ?? .opus128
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

            // Push all restored UserDefaults preferences into Rust BEFORE the first pollSnapshot().
            coreBridge.setBitrateKbps(selectedBitrate.rawValue)
            coreBridge.setEncryptedTransport(encryptedTransport)
            coreBridge.setPlaybackEnabled(playbackEnabled)
            coreBridge.setPlaybackMuted(playbackMuted)
            coreBridge.setPlaybackGain(Float(playbackGainPercent / 100.0))

            if let initial = coreBridge.pollSnapshot() {
                self.snapshot = initial
                syncSelectedTarget(from: initial.pairedDevices)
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
                    self.stopMicStream()
                    self.bannerError = reason
                    self.appendLog(reason, isWarning: true)
                }
            }

            if playbackEnabled {
                syncPlaybackEngineAsync(wantEnabled: true, bridge: coreBridge)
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
        let tickStart = CFAbsoluteTimeGetCurrent()
        guard let bridge, let next = bridge.pollSnapshot() else { return }
        if snapshot != next {
            snapshot = next
        }

        syncSelectedTarget(from: next.pairedDevices)

        if let preset = AudioBitratePreset(rawValue: next.streaming.bitrateKbps),
           preset != selectedBitrate {
            selectedBitrate = preset
            UserDefaults.standard.set(Int(preset.rawValue), forKey: DefaultsKey.selectedBitrate)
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
            reconcilePlaybackSessionProfileIfNeeded()
            appendLog("远端或本机已终止音频推流")
        }
        if !next.streaming.active && testToneEnabled {
            testToneEnabled = false
        }

        // Sync PC-to-iPhone playback state when changed remotely from desktop.
        if !isPlaybackTransitioning {
            if next.receiving.enabled != playbackEnabled {
                playbackEnabled = next.receiving.enabled
                UserDefaults.standard.set(next.receiving.enabled, forKey: DefaultsKey.playbackEnabled)
            }
            if next.receiving.muted != playbackMuted {
                playbackMuted = next.receiving.muted
                UserDefaults.standard.set(next.receiving.muted, forKey: DefaultsKey.playbackMuted)
            }
            if next.receiving.enabled != audioPlayback.isRunning {
                syncPlaybackEngineAsync(wantEnabled: next.receiving.enabled, bridge: bridge)
            }
        }

        let nextCapDiag = isMicCapturing ? micCapture.diagnosticsSnapshot() : .idle
        if captureDiagnostics != nextCapDiag {
            captureDiagnostics = nextCapDiag
        }
        let nextPbDiag = audioPlayback.diagnosticsSnapshot()
        if playbackDiagnostics != nextPbDiag {
            playbackDiagnostics = nextPbDiag
        }

        let livePeak: Float = next.streaming.active
            ? max(next.streaming.levelL, next.streaming.levelR)
            : 0.0
        if next.streaming.active || waveformHistory.contains(where: { $0 > 0.001 }) {
            waveformHistory.removeFirst()
            waveformHistory.append(livePeak)
        }

        let elapsedMs = (CFAbsoluteTimeGetCurrent() - tickStart) * 1000.0
        if abs(lastPollDurationMs - elapsedMs) >= 0.2 {
            lastPollDurationMs = elapsedMs
        }
    }

    private func syncSelectedTarget(from paired: [IosPairedDevice]) {
        if let current = selectedTargetDeviceId,
           paired.contains(where: { $0.deviceId == current }) {
            return
        }
        let fallback = paired.first?.deviceId
        if selectedTargetDeviceId != fallback {
            selectedTargetDeviceId = fallback
            UserDefaults.standard.set(fallback, forKey: DefaultsKey.selectedTarget)
        }
    }

    func selectTargetDevice(_ deviceId: String) {
        triggerHaptic(.light)
        selectedTargetDeviceId = deviceId
        UserDefaults.standard.set(deviceId, forKey: DefaultsKey.selectedTarget)
        if let name = snapshot?.pairedDevices.first(where: { $0.deviceId == deviceId })?.displayName {
            appendLog("已切换推送目标至：\(name)")
        }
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
        UserDefaults.standard.set(Int(preset.rawValue), forKey: DefaultsKey.selectedBitrate)
        bridge?.setBitrateKbps(preset.rawValue)
        appendLog("音频编码已设为：\(preset.label)")
        pollTick()
    }

    func updateHiRes24BitEnabled(_ enabled: Bool) {
        updateBitrate(enabled ? .hiresPcm24 : .losslessPcm)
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
        triggerHaptic(.light)
        encryptedTransport = enabled
        UserDefaults.standard.set(enabled, forKey: DefaultsKey.encryptedTransport)
        bridge?.setEncryptedTransport(enabled)
        appendLog(enabled ? "已开启局域网加密传输 (QUIC TLS 1.3)" : "已切换为免加密局域网 UDP 直连")
        pollTick()
    }

    func updateMicEnabled(_ enabled: Bool) {
        triggerHaptic(.light)
        micEnabled = enabled
        UserDefaults.standard.set(enabled, forKey: DefaultsKey.micEnabled)
        micCapture.setMuted(!enabled)

        if snapshot?.streaming.active == true && !testToneEnabled {
            if !enabled && isMicCapturing {
                micCapture.stop(deactivateSession: !audioPlayback.isRunning)
                isMicCapturing = false
                captureDiagnostics = .idle
                reconcilePlaybackSessionProfileIfNeeded()
                appendLog("麦克风采集已关闭，PC 监听切回全功率立体声播放模式")
                return
            } else if enabled && !isMicCapturing, let bridge {
                do {
                    try micCapture.start(outputPreference: outputRoutePreference) { samplesPtr, sampleCount in
                        bridge.pushInterleavedAudio(samples: samplesPtr, sampleCount: sampleCount)
                    }
                    isMicCapturing = true
                    reconcilePlaybackSessionProfileIfNeeded()
                    refreshActiveOutputRoute()
                    appendLog("麦克风采集通道已重新开启")
                    return
                } catch {
                    bannerError = error.localizedDescription
                    appendLog("重启麦克风失败：\(error.localizedDescription)", isWarning: true)
                    return
                }
            }
        }

        appendLog(enabled ? "麦克风采集通道已开启" : "麦克风采集已关闭")
    }

    func updateMicGainPercent(_ value: Double) {
        let clamped = max(0.0, min(value, 150.0))
        micGainPercent = clamped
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
        triggerHaptic(.light)
        playbackEnabled = enabled
        UserDefaults.standard.set(enabled, forKey: DefaultsKey.playbackEnabled)
        bridge?.setPlaybackEnabled(enabled)
        if let bridge {
            syncPlaybackEngineAsync(wantEnabled: enabled, bridge: bridge)
        }
        appendLog(enabled ? "正在开启接收电脑音频播放（后台线程初始化）..." : "正在关闭接收电脑音频播放...")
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
        playbackGainPercent = clamped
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

    private func syncPlaybackEngineAsync(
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
                    self.playbackEnabled = false
                    UserDefaults.standard.set(false, forKey: DefaultsKey.playbackEnabled)
                    bridge.setPlaybackEnabled(false)
                    self.appendLog("启动 PC 音频播放失败：\(errorMessage)", isWarning: true)
                } else if wantEnabled {
                    let modeTag = sessionProfile == .mediaPlayback ? "全功率立体声" : "双向低延迟"
                    self.appendLog("PC 音频播放已就绪（\(modeTag) · \(self.activeOutputDeviceName)，耗时 \(elapsedMs) ms）")
                } else {
                    self.appendLog("PC 音频播放已停止")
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
            triggerHaptic(.light)
        }
    }

    func updateAppearanceMode(_ mode: AppAppearanceMode) {
        triggerHaptic(.light)
        appearanceMode = mode
        UserDefaults.standard.set(mode.rawValue, forKey: DefaultsKey.appearanceMode)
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
        UserDefaults.standard.set(deviceId, forKey: DefaultsKey.selectedTarget)

        do {
            try bridge.startMicStream(deviceId: deviceId)
            micCapture.setInputGain(Float(micGainPercent / 100.0))
            micCapture.setMuted(!micEnabled)
            if micEnabled {
                try micCapture.start(outputPreference: outputRoutePreference) { samplesPtr, sampleCount in
                    bridge.pushInterleavedAudio(samples: samplesPtr, sampleCount: sampleCount)
                }
                isMicCapturing = true
                reconcilePlaybackSessionProfileIfNeeded()
            } else {
                isMicCapturing = false
            }
            refreshActiveOutputRoute()
            let mode = encryptedTransport ? "QUIC 加密" : "局域网 UDP 直连"
            let targetName = snapshot?.pairedDevices.first(where: { $0.deviceId == deviceId })?.displayName ?? deviceId
            appendLog("开始向 \(targetName) 推流（\(mode) · \(selectedBitrate.label)）")
            pollTick()
        } catch {
            micCapture.stop(deactivateSession: !audioPlayback.isRunning)
            isMicCapturing = false
            reconcilePlaybackSessionProfileIfNeeded()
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
        reconcilePlaybackSessionProfileIfNeeded()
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
        let r = snapshot?.receiving ?? .empty
        let cap = captureDiagnostics
        let pb = playbackDiagnostics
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

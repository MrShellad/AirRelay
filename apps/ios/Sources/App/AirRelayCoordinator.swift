import AVFoundation
import Foundation
import UIKit

enum MicPermissionState: Equatable {
    case undetermined
    case granted
    case denied

    var label: String {
        switch self {
        case .undetermined: return "未请求"
        case .granted: return "已授权"
        case .denied: return "已拒绝（请在系统设置中开启）"
        }
    }
}

/// Application orchestration layer connecting SwiftUI views, Rust core bridge,
/// native Bonjour discovery, and native microphone capture.
@MainActor
final class AirRelayCoordinator: ObservableObject {
    @Published private(set) var snapshot: IosCoreSnapshot?
    @Published private(set) var bonjourPublishing = false
    @Published private(set) var micPermission: MicPermissionState = .undetermined
    @Published private(set) var captureDiagnostics: MicrophoneCaptureDiagnostics = .idle
    @Published var selectedBitrate: AudioBitratePreset = .opus128
    @Published var encryptedTransport: Bool = false
    @Published var testToneEnabled: Bool = false
    @Published var bannerError: String?
    @Published var showManualConnectSheet = false
    @Published var copiedDiagnosticsNotice: Bool = false

    private static let encryptedTransportDefaultsKey = "airrelay.encrypted_transport"

    private var bridge: AirRelayCoreBridge?
    private let bonjour = BonjourDiscoveryService()
    private let micCapture = MicrophoneCaptureService()
    private var pollTimer: Timer?
    private var isMicCapturing = false

    init() {
        encryptedTransport = UserDefaults.standard.bool(forKey: Self.encryptedTransportDefaultsKey)
        refreshMicPermissionState()
        startEngine()
    }

    deinit {
        pollTimer?.invalidate()
        micCapture.stop()
        bonjour.stop()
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
                startBonjour(with: initial)
            }

            micCapture.onInterrupted = { [weak self] reason in
                Task { @MainActor in
                    guard let self else { return }
                    self.stopMicStream()
                    self.bannerError = reason
                }
            }

            pollTimer = Timer.scheduledTimer(withTimeInterval: 0.1, repeats: true) { [weak self] _ in
                Task { @MainActor in
                    self?.pollTick()
                }
            }
        } catch {
            bannerError = error.localizedDescription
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
                self?.bonjourPublishing = publishing
                if let errorMessage {
                    self?.bannerError = errorMessage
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

        if let preset = AudioBitratePreset(rawValue: next.streaming.bitrateKbps),
           preset != selectedBitrate {
            selectedBitrate = preset
        }

        // Release microphone hardware immediately if Rust stopped streaming (e.g. remote unpair).
        if isMicCapturing && !next.streaming.active {
            micCapture.stop()
            isMicCapturing = false
        }
        if !next.streaming.active && testToneEnabled {
            testToneEnabled = false
        }
        captureDiagnostics = isMicCapturing ? micCapture.diagnosticsSnapshot() : .idle
    }

    func refreshDiscovery() {
        guard let snapshot else { return }
        bannerError = nil
        bonjour.refreshBrowse(serviceType: snapshot.bonjourServiceType)
    }

    func beginPairing(deviceId: String) {
        guard let bridge else { return }
        bannerError = nil
        do {
            try bridge.beginPairing(deviceId: deviceId)
            pollTick()
        } catch {
            bannerError = snapshot?.lastError ?? error.localizedDescription
        }
    }

    func beginManualPairing(address: String) {
        guard let bridge else { return }
        bannerError = nil
        do {
            try bridge.beginManualPairing(address: address)
            showManualConnectSheet = false
            pollTick()
        } catch {
            pollTick()
            bannerError = snapshot?.lastError ?? error.localizedDescription
        }
    }

    func confirmPairing() {
        guard let bridge else { return }
        bannerError = nil
        do {
            try bridge.confirmPairing()
            pollTick()
        } catch {
            pollTick()
            bannerError = snapshot?.lastError ?? error.localizedDescription
        }
    }

    func rejectPairing() {
        bridge?.rejectPairing()
        pollTick()
    }

    func revokePairing(deviceId: String) {
        guard let bridge else { return }
        bannerError = nil
        if snapshot?.streaming.targetDeviceId == deviceId {
            stopMicStream()
        }
        do {
            try bridge.revokePairing(deviceId: deviceId)
            pollTick()
        } catch {
            bannerError = error.localizedDescription
        }
    }

    func updateBitrate(_ preset: AudioBitratePreset) {
        selectedBitrate = preset
        bridge?.setBitrateKbps(preset.rawValue)
        pollTick()
    }

    func updateEncryptedTransport(_ enabled: Bool) {
        encryptedTransport = enabled
        UserDefaults.standard.set(enabled, forKey: Self.encryptedTransportDefaultsKey)
        bridge?.setEncryptedTransport(enabled)
        pollTick()
    }

    /// Toggles 440 Hz pure sine wave test tone on an active stream to isolate mic vs network/PC.
    func updateTestToneEnabled(_ enabled: Bool) {
        guard let bridge, snapshot?.streaming.active == true else {
            testToneEnabled = false
            return
        }
        testToneEnabled = enabled
        if enabled {
            if isMicCapturing {
                micCapture.stop()
                isMicCapturing = false
            }
            bridge.setTestToneEnabled(true)
        } else {
            bridge.setTestToneEnabled(false)
            do {
                try micCapture.start { samplesPtr, sampleCount in
                    bridge.pushInterleavedAudio(samples: samplesPtr, sampleCount: sampleCount)
                }
                isMicCapturing = true
            } catch {
                bannerError = error.localizedDescription
            }
        }
        pollTick()
    }

    func copyDiagnosticsReport() {
        let s = snapshot?.streaming ?? .empty
        let cap = captureDiagnostics
        let report = """
        AirRelay iOS Diagnostics
        Device: \(snapshot?.localDeviceName ?? "—") (\(snapshot?.localDeviceId ?? "—"))
        Port: \(snapshot?.servicePort ?? 0) | Bonjour: \(bonjourPublishing)
        Target: \(s.targetDeviceName ?? "—") (\(s.targetAddress ?? "—"))
        Status: \(s.statusLabel) | Encrypted: \(s.encryptedTransport) | TestTone: \(s.testToneEnabled)
        Codec: \(s.codec ?? "—") | TargetBitrate: \(s.bitrateKbps) kbps | Measured: \(s.measuredBitrateBps.map { "\($0 / 1000) kbps" } ?? "—")
        PacketsSent: \(s.packetsSent) | PushedFrames: \(s.pushedFrames) | DroppedTxFrames: \(s.droppedTxFrames)
        Levels L/R: \(String(format: "%.3f / %.3f", s.levelL, s.levelR))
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

    func startMicStream(to deviceId: String) {
        Task {
            let granted = await ensureMicrophonePermission()
            guard granted else {
                bannerError = "未获得麦克风权限，请在“设置 → 隐私与安全性 → 麦克风”中允许 AirRelay"
                return
            }
            startMicStreamAuthorized(to: deviceId)
        }
    }

    private func startMicStreamAuthorized(to deviceId: String) {
        guard let bridge else { return }
        bannerError = nil

        do {
            try bridge.startMicStream(deviceId: deviceId)
            try micCapture.start { samplesPtr, sampleCount in
                bridge.pushInterleavedAudio(samples: samplesPtr, sampleCount: sampleCount)
            }
            isMicCapturing = true
            pollTick()
        } catch {
            micCapture.stop()
            isMicCapturing = false
            bridge.stopMicStream()
            pollTick()
            bannerError = error.localizedDescription
        }
    }

    func stopMicStream() {
        testToneEnabled = false
        micCapture.stop()
        isMicCapturing = false
        captureDiagnostics = .idle
        bridge?.stopMicStream()
        pollTick()
    }

    func dismissBannerError() {
        bannerError = nil
    }

    func openSystemSettings() {
        guard let url = URL(string: UIApplication.openSettingsURLString) else { return }
        UIApplication.shared.open(url)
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

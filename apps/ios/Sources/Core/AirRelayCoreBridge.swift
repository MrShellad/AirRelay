import AirRelayCoreFFI
import Foundation

enum AirRelayCoreError: LocalizedError {
    case initializationFailed(String)
    case encodingFailed
    case commandFailed(code: Int32)

    var errorDescription: String? {
        switch self {
        case .initializationFailed(let detail):
            return String.localizedStringWithFormat(NSLocalizedString("本地核心初始化失败：%@", comment: ""), detail)
        case .encodingFailed:
            return NSLocalizedString("本地核心参数编码失败", comment: "")
        case .commandFailed(let code):
            return String.localizedStringWithFormat(NSLocalizedString("核心命令执行失败（错误码 %d）", comment: ""), code)
        }
    }
}

/// Narrow Swift wrapper around the Rust C-ABI (`AirRelayCoreFFI`).
///
/// Decoupling rule: this is the ONLY Swift file permitted to handle raw FFI pointers.
/// SwiftUI views and platform adapters never import `AirRelayCoreFFI` directly.
final class AirRelayCoreBridge: @unchecked Sendable {
    private let handle: OpaquePointer
    private let encoder = JSONEncoder()

    init(config: IosCoreConfigPayload) throws {
        guard let jsonData = try? encoder.encode(config),
              let jsonString = String(data: jsonData, encoding: .utf8) else {
            throw AirRelayCoreError.encodingFailed
        }

        var errPtr: UnsafeMutablePointer<CChar>?
        let created = jsonString.withCString { cStr in
            airrelay_ios_create(cStr, &errPtr)
        }
        defer {
            if let errPtr {
                airrelay_ios_free_string(errPtr)
            }
        }

        guard let created else {
            let detail = errPtr.map { String(cString: $0) } ?? "无法启动 Rust 核心引擎"
            throw AirRelayCoreError.initializationFailed(detail)
        }
        self.handle = created
    }

    deinit {
        airrelay_ios_destroy(handle)
    }

    func pollSnapshot() -> IosCoreSnapshot? {
        guard let rawPtr = airrelay_ios_poll_snapshot_json(handle) else {
            return nil
        }
        defer {
            airrelay_ios_free_string(rawPtr)
        }
        let data = Data(bytes: rawPtr, count: strlen(rawPtr))
        return try? JSONDecoder().decode(IosCoreSnapshot.self, from: data)
    }

    func upsertDiscoveredPeer(hostIP: String, port: UInt16, txtRecords: [String: String]) {
        guard let txtData = try? encoder.encode(txtRecords),
              let txtJson = String(data: txtData, encoding: .utf8) else {
            return
        }
        _ = hostIP.withCString { ipPtr in
            txtJson.withCString { txtPtr in
                airrelay_ios_upsert_discovered_peer(handle, ipPtr, port, txtPtr)
            }
        }
    }

    func removeDiscoveredPeer(deviceId: String) {
        _ = deviceId.withCString { idPtr in
            airrelay_ios_remove_discovered_peer(handle, idPtr)
        }
    }

    func beginPairing(deviceId: String) throws {
        let code = deviceId.withCString { idPtr in
            airrelay_ios_begin_pairing(handle, idPtr)
        }
        guard code == Int32(AIRRELAY_IOS_OK.rawValue) else {
            throw AirRelayCoreError.commandFailed(code: code)
        }
    }

    func beginManualPairing(address: String) throws {
        let code = address.withCString { addrPtr in
            airrelay_ios_begin_manual_pairing(handle, addrPtr)
        }
        guard code == Int32(AIRRELAY_IOS_OK.rawValue) else {
            throw AirRelayCoreError.commandFailed(code: code)
        }
    }

    func confirmPairing() throws {
        let code = airrelay_ios_confirm_pairing(handle)
        guard code == Int32(AIRRELAY_IOS_OK.rawValue) else {
            throw AirRelayCoreError.commandFailed(code: code)
        }
    }

    func rejectPairing() {
        _ = airrelay_ios_reject_pairing(handle)
    }

    func revokePairing(deviceId: String) throws {
        let code = deviceId.withCString { idPtr in
            airrelay_ios_revoke_pairing(handle, idPtr)
        }
        guard code == Int32(AIRRELAY_IOS_OK.rawValue) else {
            throw AirRelayCoreError.commandFailed(code: code)
        }
    }

    func startMicStream(deviceId: String) throws {
        let code = deviceId.withCString { idPtr in
            airrelay_ios_start_mic_stream(handle, idPtr)
        }
        guard code == Int32(AIRRELAY_IOS_OK.rawValue) else {
            throw AirRelayCoreError.commandFailed(code: code)
        }
    }

    func stopMicStream() {
        _ = airrelay_ios_stop_mic_stream(handle)
    }

    func setBitrateKbps(_ kbps: UInt16) {
        _ = airrelay_ios_set_bitrate_kbps(handle, kbps)
    }

    func setEncryptedTransport(_ enabled: Bool) {
        _ = airrelay_ios_set_encrypted_transport(handle, enabled)
    }

    func setTestToneEnabled(_ enabled: Bool) {
        _ = airrelay_ios_set_test_tone_enabled(handle, enabled)
    }

    func setPlaybackEnabled(_ enabled: Bool) {
        _ = airrelay_ios_set_playback_enabled(handle, enabled)
    }

    func setDenoiseLevel(_ level: UInt8) {
        _ = airrelay_ios_set_denoise_level(handle, level)
    }

    func setPlaybackMuted(_ muted: Bool) {
        _ = airrelay_ios_set_playback_muted(handle, muted)
    }

    func setPlaybackGain(_ gain: Float) {
        _ = airrelay_ios_set_playback_gain(handle, gain)
    }

    func setInputDevices(_ devices: [IosRemoteInputDevicePayload], selectedId: String?) {
        guard let data = try? JSONEncoder().encode(devices),
              let json = String(data: data, encoding: .utf8) else {
            return
        }
        json.withCString { jsonPtr in
            if let selectedId, !selectedId.isEmpty {
                selectedId.withCString { selPtr in
                    _ = airrelay_ios_set_input_devices(handle, jsonPtr, selPtr)
                }
            } else {
                _ = airrelay_ios_set_input_devices(handle, jsonPtr, nil)
            }
        }
    }

    /// Broadcasts a low-frequency JSON `MetadataPayload` over the unified QUIC metadata channel.
    func pushMetadata(json: String) {
        json.withCString { ptr in
            _ = airrelay_ios_push_metadata_json(handle, ptr)
        }
    }

    func resetDiagnostics() {
        _ = airrelay_ios_reset_diagnostics(handle)
    }

    /// Hot-path audio sample push. Safe to invoke from the audio capture queue; never blocks.
    func pushInterleavedAudio(samples: UnsafePointer<Float>, sampleCount: Int) {
        _ = airrelay_ios_push_audio_f32(handle, samples, sampleCount)
    }

    /// Hot-path incoming PC audio sample pull. Safe to invoke from CoreAudio output render thread; never blocks.
    func pullInterleavedAudio(into outSamples: UnsafeMutablePointer<Float>, maxSamples: Int) -> Int {
        airrelay_ios_pull_audio_f32(handle, outSamples, maxSamples)
    }
}

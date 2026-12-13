import Foundation
import Network

/// Localhost UDP IPC bridge receiving pre-encoded H.264 screen frames (`b"BV"`) and
/// 48 kHz stereo `.audioApp` PCM packets (`b"BA"`) from the `AirRelayBroadcast` ReplayKit Extension.
///
/// Using loopback UDP (`127.0.0.1:48921`) requires zero paid App Group entitlements, so screen
/// broadcast works cleanly even on unsigned / sideloaded builds.
final class LocalBroadcastBridge {
    static let loopbackPort: UInt16 = 48_921

    private let bridgeQueue = DispatchQueue(
        label: "com.airrelay.ios.broadcast-bridge",
        qos: .userInitiated
    )
    private let stateLock = NSLock()
    private var listener: NWListener?
    private var connections: [NWConnection] = []
    private var lastActivityTime: CFAbsoluteTime = 0
    private var forwardSystemAudioFlag = false
    private var isStarted = false

    var onVideoChunk: ((UInt32, UInt16, UInt16, UInt64, UInt16, UInt16, UInt8, Data) -> Void)?
    var onSystemAudioSamples: ((UnsafePointer<Float>, Int) -> Void)?

    func setForwardSystemAudio(_ enabled: Bool) {
        stateLock.lock()
        forwardSystemAudioFlag = enabled
        stateLock.unlock()
    }

    var isBroadcastReceiving: Bool {
        stateLock.lock()
        let active = (CFAbsoluteTimeGetCurrent() - lastActivityTime) < 1.8
        stateLock.unlock()
        return active
    }

    deinit {
        stop()
    }

    func start() {
        bridgeQueue.async { [weak self] in
            guard let self, !self.isStarted else { return }
            guard let port = NWEndpoint.Port(rawValue: Self.loopbackPort) else { return }
            guard let listener = try? NWListener(using: .udp, on: port) else { return }

            listener.newConnectionHandler = { [weak self] conn in
                self?.acceptConnection(conn)
            }
            listener.start(queue: self.bridgeQueue)
            self.listener = listener
            self.isStarted = true
        }
    }

    func stop() {
        bridgeQueue.async { [weak self] in
            guard let self else { return }
            self.isStarted = false
            self.listener?.cancel()
            self.listener = nil
            for conn in self.connections {
                conn.cancel()
            }
            self.connections.removeAll()
            self.stateLock.lock()
            self.lastActivityTime = 0
            self.stateLock.unlock()
        }
    }

    private func acceptConnection(_ conn: NWConnection) {
        connections.append(conn)
        conn.stateUpdateHandler = { [weak self, weak conn] state in
            if case .cancelled = state, let conn {
                self?.connections.removeAll { $0 === conn }
            }
        }
        conn.start(queue: bridgeQueue)
        receiveLoop(on: conn)
    }

    private func receiveLoop(on conn: NWConnection) {
        conn.receiveMessage { [weak self] data, _, _, error in
            guard let self else { return }
            if let data, data.count >= 2 {
                self.handleDatagram(data)
            }
            if error == nil, self.isStarted {
                self.receiveLoop(on: conn)
            }
        }
    }

    private func handleDatagram(_ data: Data) {
        stateLock.lock()
        lastActivityTime = CFAbsoluteTimeGetCurrent()
        stateLock.unlock()

        let b0 = data[data.startIndex]
        let b1 = data[data.startIndex + 1]

        // 'B''V' — 20-byte header + Annex-B H.264 chunk payload
        if b0 == 0x42, b1 == 0x56, data.count > 20 {
            let width = readU16BE(data, offset: 2)
            let height = readU16BE(data, offset: 4)
            let flags = data[data.startIndex + 6]
            let frameId = readU32BE(data, offset: 8)
            let chunkIndex = readU16BE(data, offset: 12)
            let chunkCount = readU16BE(data, offset: 14)
            let tsMs = readU32BE(data, offset: 16)
            let payload = data.subdata(in: (data.startIndex + 20)..<data.endIndex)
            onVideoChunk?(
                frameId,
                chunkIndex,
                chunkCount,
                UInt64(tsMs) * 1_000,
                width,
                height,
                flags,
                payload
            )
            return
        }

        // 'B''A' — interleaved 48 kHz stereo Float32 system audio samples
        if b0 == 0x42, b1 == 0x41, data.count >= 6 {
            stateLock.lock()
            let shouldForward = forwardSystemAudioFlag
            stateLock.unlock()
            guard shouldForward else { return }
            let audioBytes = data.count - 2
            let sampleCount = audioBytes / MemoryLayout<Float>.size
            guard sampleCount > 0 else { return }
            data.withUnsafeBytes { rawBuf in
                guard let base = rawBuf.baseAddress else { return }
                let floatPtr = base.advanced(by: 2).assumingMemoryBound(to: Float.self)
                onSystemAudioSamples?(floatPtr, sampleCount)
            }
        }
    }

    private func readU16BE(_ data: Data, offset: Int) -> UInt16 {
        let i = data.startIndex + offset
        return (UInt16(data[i]) << 8) | UInt16(data[i + 1])
    }

    private func readU32BE(_ data: Data, offset: Int) -> UInt32 {
        let i = data.startIndex + offset
        return (UInt32(data[i]) << 24)
            | (UInt32(data[i + 1]) << 16)
            | (UInt32(data[i + 2]) << 8)
            | UInt32(data[i + 3])
    }
}

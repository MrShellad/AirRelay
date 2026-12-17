import CoreFoundation
import Foundation
import Network

/// Lock-light pre-allocated ring buffer for mixing ReplayKit `.audioApp` system audio
/// into the real-time `RemoteIO` microphone callback without heap allocation or blocking.
final class SystemAudioMixBuffer {
    private static let capacitySamples = 480 * 12 // 60 ms stereo @ 48 kHz
    private let lock = NSLock()
    private var ring = [Float](repeating: 0, count: capacitySamples)
    private var readIndex = 0
    private var writeIndex = 0
    private var count = 0
    private var mixedModeEnabled = false
    private var rtScratch = [Float](repeating: 0, count: 4_096)

    func setMixedMode(_ enabled: Bool) {
        lock.lock()
        mixedModeEnabled = enabled
        if !enabled {
            readIndex = 0
            writeIndex = 0
            count = 0
        }
        lock.unlock()
    }

    func clear() {
        lock.lock()
        readIndex = 0
        writeIndex = 0
        count = 0
        lock.unlock()
    }

    /// Called on `LocalBroadcastBridge`'s background UDP queue when `.audioApp` PCM arrives.
    /// In mixed mode, enqueues into the ring buffer for lock-free mixing on the mic render thread;
    /// in system-audio-only mode, forwards directly to `directDeliver`.
    func routeSystemAudio(
        samples: UnsafePointer<Float>,
        sampleCount: Int,
        directDeliver: (UnsafePointer<Float>, Int) -> Void
    ) {
        guard sampleCount > 0 else { return }
        lock.lock()
        let isMixed = mixedModeEnabled
        if isMixed {
            let cap = Self.capacitySamples
            if sampleCount >= cap {
                let startOffset = sampleCount - cap
                for i in 0..<cap {
                    ring[i] = samples[startOffset + i]
                }
                readIndex = 0
                writeIndex = 0
                count = cap
            } else {
                let overflow = (count + sampleCount) - cap
                if overflow > 0 {
                    let drop = (overflow + 1) & ~1
                    readIndex = (readIndex + min(drop, count)) % cap
                    count = max(0, count - min(drop, count))
                }
                for i in 0..<sampleCount {
                    ring[writeIndex] = samples[i]
                    writeIndex = (writeIndex + 1) % cap
                }
                count += sampleCount
            }
            lock.unlock()
            return
        }
        lock.unlock()
        directDeliver(samples, sampleCount)
    }

    /// Called on the real-time `RemoteIO` capture thread. Never blocks and never allocates.
    func mixWithMicIfNeeded(
        micSamples: UnsafePointer<Float>,
        sampleCount: Int,
        deliver: (UnsafePointer<Float>, Int) -> Void
    ) {
        guard sampleCount > 0, sampleCount <= rtScratch.count else {
            deliver(micSamples, sampleCount)
            return
        }
        guard lock.try() else {
            deliver(micSamples, sampleCount)
            return
        }
        if !mixedModeEnabled || count == 0 {
            lock.unlock()
            deliver(micSamples, sampleCount)
            return
        }

        let cap = Self.capacitySamples
        let available = min(sampleCount, count)
        for i in 0..<available {
            let sys = ring[readIndex]
            readIndex = (readIndex + 1) % cap
            let summed = micSamples[i] + sys
            rtScratch[i] = max(-1.0, min(1.0, summed))
        }
        count -= available
        lock.unlock()

        if available < sampleCount {
            for i in available..<sampleCount {
                rtScratch[i] = micSamples[i]
            }
        }

        rtScratch.withUnsafeBufferPointer { buf in
            if let base = buf.baseAddress {
                deliver(base, sampleCount)
            }
        }
    }
}

/// Localhost UDP IPC bridge receiving pre-encoded H.264 screen frames (`b"BV"`),
/// 48 kHz stereo `.audioApp` PCM packets (`b"BA"`), and heartbeats (`b"BH"`) from the
/// `AirRelayBroadcast` ReplayKit Extension.
///
/// Also sends cross-process Darwin notifications + UDP control replies to toggle audio-only
/// mode and terminate the system screen broadcast automatically when capture/streaming stops.
final class LocalBroadcastBridge {
    static let loopbackPort: UInt16 = 48_921

    static let darwinStopName = "com.airrelay.ios.broadcast.stop" as CFString
    static let darwinAudioOnlyOnName = "com.airrelay.ios.broadcast.audio_only.on" as CFString
    static let darwinAudioOnlyOffName = "com.airrelay.ios.broadcast.audio_only.off" as CFString

    private let bridgeQueue = DispatchQueue(
        label: "com.airrelay.ios.broadcast-bridge",
        qos: .userInitiated
    )
    private let stateLock = NSLock()
    private var listener: NWListener?
    private var connections: [NWConnection] = []
    private var lastActivityTime: CFAbsoluteTime = 0
    private var forwardVideoFlag = true
    private var forwardSystemAudioFlag = false
    private var audioOnlyModeFlag = false
    private var isStarted = false
    private var alignedAudioScratch = [Float](repeating: 0, count: 2_048)

    var onVideoChunk: ((UInt32, UInt16, UInt16, UInt64, UInt16, UInt16, UInt8, Data) -> Void)?
    var onSystemAudioSamples: ((UnsafePointer<Float>, Int) -> Void)?

    var isBroadcastReceiving: Bool {
        stateLock.lock()
        let active = (CFAbsoluteTimeGetCurrent() - lastActivityTime) < 2.2
        stateLock.unlock()
        return active
    }

    deinit {
        stop(stopRemoteBroadcast: false)
    }

    func setCaptureModes(forwardVideo: Bool, forwardSystemAudio: Bool, audioOnlyExtension: Bool) {
        stateLock.lock()
        forwardVideoFlag = forwardVideo
        forwardSystemAudioFlag = forwardSystemAudio
        audioOnlyModeFlag = audioOnlyExtension
        stateLock.unlock()

        Self.postDarwinNotification(audioOnlyExtension ? Self.darwinAudioOnlyOnName : Self.darwinAudioOnlyOffName)
        let cmd = Data(audioOnlyExtension ? [0x41, 0x4F, 0x31] : [0x41, 0x4F, 0x30]) // "AO1" / "AO0"
        bridgeQueue.async { [weak self] in
            guard let self else { return }
            for conn in self.connections {
                conn.send(content: cmd, completion: .idempotent)
            }
        }
    }

    /// Signals the ReplayKit `AirRelayBroadcast` extension to stop immediately via both
    /// cross-process Darwin notification and active loopback UDP control packet.
    func requestStopSystemBroadcast() {
        Self.postDarwinNotification(Self.darwinStopName)
        let stopCmd = Data([0x53, 0x54, 0x4F, 0x50]) // "STOP"
        bridgeQueue.async { [weak self] in
            guard let self else { return }
            for conn in self.connections {
                conn.send(content: stopCmd, completion: .idempotent)
            }
        }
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

    func stop(stopRemoteBroadcast: Bool = false) {
        if stopRemoteBroadcast {
            requestStopSystemBroadcast()
        }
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

        // Immediately sync current audio-only flag to the newly connected broadcast extension.
        stateLock.lock()
        let audioOnly = audioOnlyModeFlag
        stateLock.unlock()
        let cmd = Data(audioOnly ? [0x41, 0x4F, 0x31] : [0x41, 0x4F, 0x30])
        conn.send(content: cmd, completion: .idempotent)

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
        let shouldForwardVideo = forwardVideoFlag
        let shouldForwardAudio = forwardSystemAudioFlag
        stateLock.unlock()

        let b0 = data[data.startIndex]
        let b1 = data[data.startIndex + 1]

        // 'B''H' — heartbeat from broadcast extension
        if b0 == 0x42, b1 == 0x48 {
            return
        }

        // 'B''V' — 20-byte header + Annex-B H.264 chunk payload
        if b0 == 0x42, b1 == 0x56, data.count > 20 {
            guard shouldForwardVideo else { return }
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

        // 'B''A' — 4-byte aligned header ('B','A',seqHi,seqLo) + interleaved 48 kHz stereo Float32
        if b0 == 0x42, b1 == 0x41, data.count >= 12 {
            guard shouldForwardAudio else { return }
            let audioBytes = (data.count - 4) & ~7
            let sampleCount = audioBytes / MemoryLayout<Float>.size
            guard sampleCount > 0 else { return }
            if alignedAudioScratch.count < sampleCount {
                alignedAudioScratch = [Float](repeating: 0, count: sampleCount)
            }
            alignedAudioScratch.withUnsafeMutableBytes { dstRaw in
                data.copyBytes(to: dstRaw, from: (data.startIndex + 4)..<(data.startIndex + 4 + audioBytes))
            }
            alignedAudioScratch.withUnsafeBufferPointer { buf in
                if let ptr = buf.baseAddress {
                    onSystemAudioSamples?(ptr, sampleCount)
                }
            }
        }
    }

    private static func postDarwinNotification(_ name: CFString) {
        let center = CFNotificationCenterGetDarwinNotifyCenter()
        CFNotificationCenterPostNotification(center, CFNotificationName(name), nil, nil, true)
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

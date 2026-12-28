import Foundation
import Network

/// Live rate-limited video streaming telemetry projected from `VideoUdpSender` to UI.
struct VideoStreamTelemetry: Equatable {
    let active: Bool
    let sourceLabel: String
    let width: Int
    let height: Int
    let fps: Int
    let bitrateBps: UInt64
    let framesSent: UInt64
    let droppedFrames: UInt64
    let targetEndpoint: String?

    static let idle = VideoStreamTelemetry(
        active: false,
        sourceLabel: "未开启",
        width: 0,
        height: 0,
        fps: 0,
        bitrateBps: 0,
        framesSent: 0,
        droppedFrames: 0,
        targetEndpoint: nil
    )

    var resolutionLabel: String {
        guard width > 0, height > 0 else { return "—" }
        return "\(width)×\(height)"
    }
}

/// MTU-safe LAN UDP sender implementing AirRelay's canonical `VideoChunkPacket` (`b"AV"`, `port + 2000`).
///
/// Decoupling & backpressure rules (`docs/architecture.md`):
/// - Drops expired non-keyframes when in-flight UDP sends exceed the bounded ceiling.
/// - Never blocks camera capture or `@MainActor`.
final class VideoUdpSender {
    static let videoPortOffset: UInt16 = 2_000
    static let maxChunkPayloadBytes: Int = 1_120
    private static let maxInFlightDatagrams: Int = 64
    // Eight 60 fps frames (~133 ms) match the desktop CastFramePacer window for smooth TCP casting.
    private static let maxInFlightTcpFrames: Int = 8
    private static let tcpReconnectCooldownSec: CFAbsoluteTime = 1.5
    private static let protocolMajor: UInt16 = 0

    private let sendQueue = DispatchQueue(
        label: "com.airrelay.ios.video-udp-send",
        qos: .userInitiated
    )
    private let statsLock = NSLock()
    private let pendingFrameSlots = DispatchSemaphore(value: 6)
    // Bounds the loopback-to-LAN relay before dispatch and until Network.framework has
    // processed each datagram. Screen keyframes use the same ceiling as other fragments.
    private let relayDatagramSlots = DispatchSemaphore(value: 256)

    private var connection: NWConnection?
    private var tcpConnection: NWConnection?
    private var tcpReady = false
    private var tcpTargetHost: String?
    private var tcpTargetPort: NWEndpoint.Port?
    private var lastTcpConnectAttempt: CFAbsoluteTime = 0
    private var inFlightTcpFrames: Int = 0
    private var localDeviceIdBytes: Data = Data()
    private var frameCounter: UInt32 = 0
    private var inFlightDatagrams: Int = 0
    private var isRunning = false
    private var targetEndpointLabel: String?
    private var sourceLabel: String = "摄像头"

    // Rolling 1-second telemetry counters
    private var windowStart = CFAbsoluteTimeGetCurrent()
    private var windowBytes: UInt64 = 0
    private var windowFrames: UInt64 = 0
    private var lastWidth: Int = 0
    private var lastHeight: Int = 0
    private var lastFps: Int = 0
    private var lastBitrateBps: UInt64 = 0
    private var totalFramesSent: UInt64 = 0
    private var totalDroppedFrames: UInt64 = 0

    static func videoPort(forServicePort servicePort: UInt16) -> UInt16 {
        if servicePort <= UInt16.max - videoPortOffset {
            return servicePort + videoPortOffset
        }
        return servicePort - videoPortOffset
    }

    deinit {
        stop()
    }

    func start(
        targetHost: String,
        servicePort: UInt16,
        localDeviceId: String,
        sourceLabel: String
    ) {
        let videoPortValue = Self.videoPort(forServicePort: servicePort)
        guard let nwPort = NWEndpoint.Port(rawValue: videoPortValue) else { return }

        sendQueue.async { [weak self] in
            guard let self else { return }
            self.connection?.cancel()
            self.tcpConnection?.cancel()
            self.tcpReady = false
            self.inFlightTcpFrames = 0

            let conn = NWConnection(
                host: NWEndpoint.Host(targetHost),
                port: nwPort,
                using: .udp
            )
            conn.start(queue: self.sendQueue)
            self.connection = conn

            self.tcpTargetHost = targetHost
            self.tcpTargetPort = nwPort
            self.startTcpConnectionLocked(host: targetHost, port: nwPort)
            self.localDeviceIdBytes = Data(localDeviceId.utf8.prefix(128))
            self.frameCounter = 0
            self.inFlightDatagrams = 0
            self.isRunning = true

            self.statsLock.lock()
            self.sourceLabel = sourceLabel
            self.targetEndpointLabel = "\(targetHost):\(videoPortValue)"
            self.windowStart = CFAbsoluteTimeGetCurrent()
            self.windowBytes = 0
            self.windowFrames = 0
            self.lastFps = 0
            self.lastBitrateBps = 0
            self.totalFramesSent = 0
            self.totalDroppedFrames = 0
            self.statsLock.unlock()
        }
    }

    private func startTcpConnectionLocked(host: String, port: NWEndpoint.Port) {
        self.lastTcpConnectAttempt = CFAbsoluteTimeGetCurrent()
        self.tcpConnection?.cancel()
        self.tcpReady = false
        self.inFlightTcpFrames = 0

        let tcpOptions = NWProtocolTCP.Options()
        tcpOptions.noDelay = true
        let tcpParams = NWParameters(tls: nil, tcp: tcpOptions)
        let tcp = NWConnection(
            host: NWEndpoint.Host(host),
            port: port,
            using: tcpParams
        )
        tcp.stateUpdateHandler = { [weak self] state in
            guard let self else { return }
            switch state {
            case .ready:
                self.tcpReady = true
            case .failed, .cancelled:
                self.tcpReady = false
            default:
                break
            }
        }
        tcp.start(queue: self.sendQueue)
        self.tcpConnection = tcp
    }

    func stop() {
        sendQueue.async { [weak self] in
            guard let self else { return }
            self.isRunning = false
            self.connection?.cancel()
            self.connection = nil
            self.tcpConnection?.cancel()
            self.tcpConnection = nil
            self.tcpReady = false
            self.tcpTargetHost = nil
            self.tcpTargetPort = nil
            self.inFlightTcpFrames = 0
            self.inFlightDatagrams = 0

            self.statsLock.lock()
            self.lastFps = 0
            self.lastBitrateBps = 0
            self.lastWidth = 0
            self.lastHeight = 0
            self.targetEndpointLabel = nil
            self.statsLock.unlock()
        }
    }

    func sendEncodedFrame(_ frame: EncodedVideoFrame) {
        guard pendingFrameSlots.wait(timeout: .now()) == .success else {
            statsLock.lock()
            totalDroppedFrames &+= 1
            statsLock.unlock()
            return
        }
        sendQueue.async { [weak self] in
            defer { self?.pendingFrameSlots.signal() }
            guard let self, self.isRunning, let conn = self.connection else { return }
            let payload = frame.annexBData
            guard !payload.isEmpty else { return }

            let chunkSize = Self.maxChunkPayloadBytes
            let chunkCount = (payload.count + chunkSize - 1) / chunkSize
            guard chunkCount > 0, chunkCount <= Int(UInt16.max) else { return }

            if !frame.isKeyframe && self.inFlightDatagrams + chunkCount > Self.maxInFlightDatagrams {
                self.statsLock.lock()
                self.totalDroppedFrames &+= 1
                self.statsLock.unlock()
                return
            }

            self.frameCounter &+= 1
            let frameId = self.frameCounter
            var flags: UInt8 = 0
            if frame.isKeyframe { flags |= 1 << 0 }
            if frame.isScreenBroadcast { flags |= 1 << 1 }

            // Prefer reliable TCP (`b"AVS1"`) for smooth casting; auto-reconnect after transient drops.
            if !self.tcpReady,
               let host = self.tcpTargetHost,
               let port = self.tcpTargetPort,
               CFAbsoluteTimeGetCurrent() - self.lastTcpConnectAttempt >= Self.tcpReconnectCooldownSec {
                self.startTcpConnectionLocked(host: host, port: port)
            }
            if self.tcpReady, let tcp = self.tcpConnection {
                if !frame.isKeyframe && self.inFlightTcpFrames >= Self.maxInFlightTcpFrames {
                    self.statsLock.lock()
                    self.totalDroppedFrames &+= 1
                    self.statsLock.unlock()
                    return
                }
                let wire = self.buildTcpStreamFrame(
                    frameId: frameId,
                    timestampUs: frame.timestampUs,
                    width: UInt16(clamping: frame.width),
                    height: UInt16(clamping: frame.height),
                    flags: flags,
                    payload: payload
                )
                self.inFlightTcpFrames += 1
                tcp.send(content: wire, completion: .contentProcessed { [weak self] error in
                    guard let self else { return }
                    self.inFlightTcpFrames = max(0, self.inFlightTcpFrames - 1)
                    if error != nil {
                        self.tcpReady = false
                    }
                })
                self.recordSentFrame(width: frame.width, height: frame.height, bytes: UInt64(wire.count))
                return
            }

            var sentBytesThisFrame: UInt64 = 0
            for idx in 0..<chunkCount {
                let start = idx * chunkSize
                let end = min(start + chunkSize, payload.count)
                let slice = payload[start..<end]
                let packet = self.buildWirePacket(
                    frameId: frameId,
                    chunkIndex: UInt16(idx),
                    chunkCount: UInt16(chunkCount),
                    timestampUs: frame.timestampUs,
                    width: UInt16(clamping: frame.width),
                    height: UInt16(clamping: frame.height),
                    flags: flags,
                    chunkPayload: slice
                )
                sentBytesThisFrame &+= UInt64(packet.count)
                self.inFlightDatagrams += 1
                conn.send(content: packet, completion: .contentProcessed { [weak self] _ in
                    guard let self else { return }
                    self.inFlightDatagrams = max(0, self.inFlightDatagrams - 1)
                })
            }

            self.recordSentFrame(width: frame.width, height: frame.height, bytes: sentBytesThisFrame)
        }
    }

    /// Relays a pre-chunked Annex-B video fragment (from the ReplayKit Broadcast Extension)
    /// directly onto the canonical `b"AV"` LAN UDP stream with zero re-encoding.
    func relayPreChunkedPacket(
        frameId: UInt32,
        chunkIndex: UInt16,
        chunkCount: UInt16,
        timestampUs: UInt64,
        width: UInt16,
        height: UInt16,
        flags: UInt8,
        chunkPayload: Data
    ) {
        let slots = relayDatagramSlots
        guard slots.wait(timeout: .now()) == .success else {
            if chunkIndex == 0 {
                statsLock.lock()
                totalDroppedFrames &+= 1
                statsLock.unlock()
            }
            return
        }
        sendQueue.async { [weak self] in
            guard let self, self.isRunning, let conn = self.connection else {
                slots.signal()
                return
            }

            let packet = self.buildWirePacket(
                frameId: frameId,
                chunkIndex: chunkIndex,
                chunkCount: chunkCount,
                timestampUs: timestampUs,
                width: width,
                height: height,
                flags: flags | (1 << 1),
                chunkPayload: chunkPayload
            )
            conn.send(content: packet, completion: .contentProcessed { _ in
                slots.signal()
            })

            self.recordRelayedChunk(
                width: Int(width),
                height: Int(height),
                bytes: UInt64(packet.count),
                isFrameEnd: chunkIndex + 1 == chunkCount
            )
        }
    }

    func telemetrySnapshot() -> VideoStreamTelemetry {
        statsLock.lock()
        defer { statsLock.unlock() }
        guard let target = targetEndpointLabel else {
            return .idle
        }
        let now = CFAbsoluteTimeGetCurrent()
        let stale = (now - windowStart) > 2.5
        return VideoStreamTelemetry(
            active: true,
            sourceLabel: sourceLabel,
            width: lastWidth,
            height: lastHeight,
            fps: stale ? 0 : lastFps,
            bitrateBps: stale ? 0 : lastBitrateBps,
            framesSent: totalFramesSent,
            droppedFrames: totalDroppedFrames,
            targetEndpoint: target
        )
    }

    private func buildTcpStreamFrame(
        frameId: UInt32,
        timestampUs: UInt64,
        width: UInt16,
        height: UInt16,
        flags: UInt8,
        payload: Data
    ) -> Data {
        let idLen = UInt16(min(localDeviceIdBytes.count, 128))
        let payloadLen = UInt32(payload.count)
        var data = Data(capacity: 32 + Int(idLen) + payload.count)
        data.append(contentsOf: [0x41, 0x56, 0x53, 0x31]) // "AVS1"
        var majorBE = Self.protocolMajor.bigEndian
        var frameIdBE = frameId.bigEndian
        var tsBE = timestampUs.bigEndian
        var wBE = width.bigEndian
        var hBE = height.bigEndian
        var idLenBE = idLen.bigEndian
        var reservedBE: UInt16 = 0
        var payloadLenBE = payloadLen.bigEndian
        withUnsafeBytes(of: &majorBE) { data.append(contentsOf: $0) }
        withUnsafeBytes(of: &frameIdBE) { data.append(contentsOf: $0) }
        withUnsafeBytes(of: &tsBE) { data.append(contentsOf: $0) }
        withUnsafeBytes(of: &wBE) { data.append(contentsOf: $0) }
        withUnsafeBytes(of: &hBE) { data.append(contentsOf: $0) }
        data.append(1) // VideoCodec::H264AnnexB
        data.append(flags)
        withUnsafeBytes(of: &idLenBE) { data.append(contentsOf: $0) }
        withUnsafeBytes(of: &reservedBE) { data.append(contentsOf: $0) }
        withUnsafeBytes(of: &payloadLenBE) { data.append(contentsOf: $0) }
        data.append(localDeviceIdBytes.prefix(Int(idLen)))
        data.append(payload)
        return data
    }

    private func buildWirePacket(
        frameId: UInt32,
        chunkIndex: UInt16,
        chunkCount: UInt16,
        timestampUs: UInt64,
        width: UInt16,
        height: UInt16,
        flags: UInt8,
        chunkPayload: Data
    ) -> Data {
        var packet = Data(capacity: 28 + localDeviceIdBytes.count + chunkPayload.count)
        packet.append(0x41) // 'A'
        packet.append(0x56) // 'V'
        appendBE(&packet, Self.protocolMajor)
        appendBE(&packet, frameId)
        appendBE(&packet, chunkIndex)
        appendBE(&packet, chunkCount)
        appendBE(&packet, timestampUs)
        appendBE(&packet, width)
        appendBE(&packet, height)
        packet.append(1) // VideoCodec::H264AnnexB
        packet.append(flags)
        packet.append(UInt8(truncatingIfNeeded: localDeviceIdBytes.count))
        packet.append(0)
        packet.append(localDeviceIdBytes)
        packet.append(chunkPayload)
        return packet
    }

    private func recordSentFrame(width: Int, height: Int, bytes: UInt64) {
        statsLock.lock()
        lastWidth = width
        lastHeight = height
        totalFramesSent &+= 1
        windowFrames &+= 1
        windowBytes &+= bytes
        rollTelemetryWindowLocked()
        statsLock.unlock()
    }

    private func recordRelayedChunk(width: Int, height: Int, bytes: UInt64, isFrameEnd: Bool) {
        statsLock.lock()
        lastWidth = width
        lastHeight = height
        windowBytes &+= bytes
        if isFrameEnd {
            totalFramesSent &+= 1
            windowFrames &+= 1
        }
        rollTelemetryWindowLocked()
        statsLock.unlock()
    }

    private func rollTelemetryWindowLocked() {
        let now = CFAbsoluteTimeGetCurrent()
        let elapsed = now - windowStart
        if elapsed >= 0.8 {
            lastFps = Int((Double(windowFrames) / elapsed).rounded())
            lastBitrateBps = UInt64(Double(windowBytes * 8) / elapsed)
            windowStart = now
            windowFrames = 0
            windowBytes = 0
        }
    }

    private func appendBE<T: FixedWidthInteger>(_ data: inout Data, _ value: T) {
        var be = value.bigEndian
        withUnsafeBytes(of: &be) { bytes in
            data.append(contentsOf: bytes)
        }
    }
}

import AVFoundation
import CoreFoundation
import CoreMedia
import CoreVideo
import Foundation
import Network
import ReplayKit
import VideoToolbox

private final class BroadcastEncoderBox {
    var onEncoded: ((Data, Int, Int, Bool, UInt32) -> Void)?
    var width: Int = 720
    var height: Int = 1280
}

private let darwinStopNotificationName = "com.airrelay.ios.broadcast.stop" as CFString
private let darwinAudioOnlyOnName = "com.airrelay.ios.broadcast.audio_only.on" as CFString
private let darwinAudioOnlyOffName = "com.airrelay.ios.broadcast.audio_only.off" as CFString

private func darwinBroadcastCallback(
    center: CFNotificationCenter?,
    observer: UnsafeMutableRawPointer?,
    name: CFNotificationName?,
    object: UnsafeRawPointer?,
    userInfo: CFDictionary?
) {
    guard let observer, let name else { return }
    let handler = Unmanaged<SampleHandler>.fromOpaque(observer).takeUnretainedValue()
    let rawName = name.rawValue as String
    if rawName == (darwinStopNotificationName as String) {
        handler.handleRemoteStopRequest()
    } else if rawName == (darwinAudioOnlyOnName as String) {
        handler.setAudioOnlyMode(true)
    } else if rawName == (darwinAudioOnlyOffName as String) {
        handler.setAudioOnlyMode(false)
    }
}

/// Lightweight ReplayKit Broadcast Upload Extension (`< 50 MB` memory budget).
///
/// Supports both full screen video + `.audioApp` streaming AND ultra-low-overhead audio-only
/// mode (skipping VideoToolbox completely), plus automatic termination via Darwin notification
/// when the main AirRelay app stops capture or stops streaming.
final class SampleHandler: RPBroadcastSampleHandler {
    private static let loopbackPort: UInt16 = 48_921
    private static let maxChunkPayload: Int = 1_100
    private static let targetBitrateBps: Int = 4_000_000

    private let workQueue = DispatchQueue(
        label: "com.airrelay.ios.broadcast.work",
        qos: .userInitiated
    )
    private var connection: NWConnection?
    private var heartbeatTimer: DispatchSourceTimer?
    private var vtSession: VTCompressionSession?
    private var encoderBox: BroadcastEncoderBox?
    private var encodedWidth: Int = 0
    private var encodedHeight: Int = 0
    private var frameCounter: UInt32 = 0
    private var audioPacketSeq: UInt16 = 0
    private var audioConverter: AVAudioConverter?
    private var audioConverterSourceRate: Double = 0
    private var audioOnlyMode = false
    private var isStopping = false

    override func broadcastStarted(withSetupInfo setupInfo: [String: NSObject]?) {
        registerDarwinObservers()
        workQueue.async { [weak self] in
            guard let self else { return }
            self.isStopping = false
            self.frameCounter = 0
            if let port = NWEndpoint.Port(rawValue: Self.loopbackPort) {
                let conn = NWConnection(
                    host: NWEndpoint.Host("127.0.0.1"),
                    port: port,
                    using: .udp
                )
                conn.start(queue: self.workQueue)
                self.connection = conn
                self.startControlReceiveLoop(on: conn)
                self.startHeartbeatTimerLocked()
            }
        }
    }

    override func broadcastPaused() {
        // ReplayKit pauses sample delivery automatically.
    }

    override func broadcastResumed() {
        // Sample delivery resumes automatically.
    }

    override func broadcastFinished() {
        unregisterDarwinObservers()
        workQueue.sync {
            heartbeatTimer?.cancel()
            heartbeatTimer = nil
            audioConverter = nil
            audioConverterSourceRate = 0
            teardownEncoderLocked()
            connection?.cancel()
            connection = nil
        }
    }

    func setAudioOnlyMode(_ enabled: Bool) {
        workQueue.async { [weak self] in
            guard let self else { return }
            self.audioOnlyMode = enabled
            if enabled {
                self.teardownEncoderLocked()
            }
        }
    }

    func handleRemoteStopRequest() {
        workQueue.async { [weak self] in
            guard let self, !self.isStopping else { return }
            self.isStopping = true
            self.heartbeatTimer?.cancel()
            self.heartbeatTimer = nil
            self.teardownEncoderLocked()
            DispatchQueue.main.async {
                let error = NSError(
                    domain: "com.airrelay.ios.broadcast",
                    code: 0,
                    userInfo: [
                        NSLocalizedFailureReasonErrorKey: "AirRelay 已停止采集，屏幕广播已自动结束"
                    ]
                )
                self.finishBroadcastWithError(error)
            }
        }
    }

    override func processSampleBuffer(
        _ sampleBuffer: CMSampleBuffer,
        with sampleBufferType: RPSampleBufferType
    ) {
        switch sampleBufferType {
        case .video:
            guard let pixelBuffer = CMSampleBufferGetImageBuffer(sampleBuffer) else { return }
            let pts = CMSampleBufferGetPresentationTimeStamp(sampleBuffer)
            workQueue.async { [weak self] in
                guard let self, !self.audioOnlyMode, !self.isStopping else { return }
                self.encodeVideoFrameLocked(pixelBuffer: pixelBuffer, pts: pts)
            }
        case .audioApp:
            workQueue.async { [weak self] in
                guard let self, !self.isStopping else { return }
                if let pcmData = self.extractResampled48kStereoFloat32Locked(from: sampleBuffer) {
                    self.sendSystemAudioLocked(pcmData)
                }
            }
        case .audioMic:
            // Microphone audio is handled directly by the main app's low-latency RemoteIO engine.
            break
        @unknown default:
            break
        }
    }

    private func registerDarwinObservers() {
        let center = CFNotificationCenterGetDarwinNotifyCenter()
        let observer = Unmanaged.passUnretained(self).toOpaque()
        CFNotificationCenterAddObserver(
            center,
            observer,
            darwinBroadcastCallback,
            darwinStopNotificationName,
            nil,
            .deliverImmediately
        )
        CFNotificationCenterAddObserver(
            center,
            observer,
            darwinBroadcastCallback,
            darwinAudioOnlyOnName,
            nil,
            .deliverImmediately
        )
        CFNotificationCenterAddObserver(
            center,
            observer,
            darwinBroadcastCallback,
            darwinAudioOnlyOffName,
            nil,
            .deliverImmediately
        )
    }

    private func unregisterDarwinObservers() {
        let center = CFNotificationCenterGetDarwinNotifyCenter()
        let observer = Unmanaged.passUnretained(self).toOpaque()
        CFNotificationCenterRemoveEveryObserver(center, observer)
    }

    private func startControlReceiveLoop(on conn: NWConnection) {
        conn.receiveMessage { [weak self] data, _, _, error in
            guard let self, !self.isStopping else { return }
            if let data, let text = String(data: data, encoding: .utf8) {
                if text == "STOP" {
                    self.handleRemoteStopRequest()
                    return
                } else if text == "AO1" {
                    self.audioOnlyMode = true
                    self.teardownEncoderLocked()
                } else if text == "AO0" {
                    self.audioOnlyMode = false
                }
            }
            if error == nil {
                self.startControlReceiveLoop(on: conn)
            }
        }
    }

    private func startHeartbeatTimerLocked() {
        heartbeatTimer?.cancel()
        let timer = DispatchSource.makeTimerSource(queue: workQueue)
        timer.schedule(deadline: .now(), repeating: .milliseconds(800))
        timer.setEventHandler { [weak self] in
            guard let self, !self.isStopping, let conn = self.connection else { return }
            conn.send(content: Data([0x42, 0x48]), completion: .idempotent) // "BH"
        }
        timer.resume()
        heartbeatTimer = timer
    }

    private func encodeVideoFrameLocked(pixelBuffer: CVPixelBuffer, pts: CMTime) {
        let srcW = CVPixelBufferGetWidth(pixelBuffer)
        let srcH = CVPixelBufferGetHeight(pixelBuffer)
        let (targetW, targetH) = Self.scaledDimensions(width: srcW, height: srcH, maxLongEdge: 1280)

        if vtSession == nil || encodedWidth != targetW || encodedHeight != targetH {
            configureEncoderLocked(width: targetW, height: targetH)
        }
        guard let session = vtSession else { return }

        var flagsOut = VTEncodeInfoFlags()
        VTCompressionSessionEncodeFrame(
            session,
            imageBuffer: pixelBuffer,
            presentationTimeStamp: pts,
            duration: CMTime(value: 1, timescale: 30),
            frameProperties: nil,
            sourceFrameRefcon: nil,
            infoFlagsOut: &flagsOut
        )
    }

    private func configureEncoderLocked(width: Int, height: Int) {
        teardownEncoderLocked()

        let box = BroadcastEncoderBox()
        box.width = width
        box.height = height
        box.onEncoded = { [weak self] annexB, w, h, isKeyframe, tsMs in
            self?.sendVideoAnnexBLocked(
                annexB: annexB,
                width: w,
                height: h,
                isKeyframe: isKeyframe,
                tsMs: tsMs
            )
        }

        var created: VTCompressionSession?
        let status = VTCompressionSessionCreate(
            allocator: kCFAllocatorDefault,
            width: Int32(width),
            height: Int32(height),
            codecType: kCMVideoCodecType_H264,
            encoderSpecification: nil,
            imageBufferAttributes: nil,
            compressedDataAllocator: nil,
            outputCallback: broadcastVTCallback,
            refcon: Unmanaged.passUnretained(box).toOpaque(),
            compressionSessionOut: &created
        )
        guard status == noErr, let session = created else { return }

        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_RealTime, value: kCFBooleanTrue)
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_AllowFrameReordering, value: kCFBooleanFalse)
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_ProfileLevel, value: kVTProfileLevel_H264_Baseline_AutoLevel)
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_ExpectedFrameRate, value: NSNumber(value: 30))
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_MaxKeyFrameInterval, value: NSNumber(value: 60))
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_AverageBitRate, value: NSNumber(value: Self.targetBitrateBps))
        VTCompressionSessionPrepareToEncodeFrames(session)

        vtSession = session
        encoderBox = box
        encodedWidth = width
        encodedHeight = height
    }

    private func teardownEncoderLocked() {
        if let session = vtSession {
            VTCompressionSessionCompleteFrames(session, untilPresentationTimeStamp: .invalid)
            VTCompressionSessionInvalidate(session)
            vtSession = nil
        }
        encoderBox = nil
    }

    private func sendVideoAnnexBLocked(
        annexB: Data,
        width: Int,
        height: Int,
        isKeyframe: Bool,
        tsMs: UInt32
    ) {
        guard let conn = connection, !annexB.isEmpty else { return }
        let chunkSize = Self.maxChunkPayload
        let chunkCount = (annexB.count + chunkSize - 1) / chunkSize
        guard chunkCount > 0, chunkCount <= Int(UInt16.max) else { return }

        frameCounter &+= 1
        let frameId = frameCounter
        let flags: UInt8 = (isKeyframe ? 1 : 0) | (1 << 1)
        let w16 = UInt16(clamping: width)
        let h16 = UInt16(clamping: height)
        let cnt16 = UInt16(chunkCount)

        for idx in 0..<chunkCount {
            let start = idx * chunkSize
            let end = min(start + chunkSize, annexB.count)
            var packet = Data(capacity: 20 + (end - start))
            packet.append(0x42) // 'B'
            packet.append(0x56) // 'V'
            appendBE(&packet, w16)
            appendBE(&packet, h16)
            packet.append(flags)
            packet.append(0)
            appendBE(&packet, frameId)
            appendBE(&packet, UInt16(idx))
            appendBE(&packet, cnt16)
            appendBE(&packet, tsMs)
            packet.append(annexB[start..<end])
            conn.send(content: packet, completion: .idempotent)
        }
    }

    private func sendSystemAudioLocked(_ stereoFloatData: Data) {
        guard let conn = connection, !stereoFloatData.isEmpty else { return }
        // 480 stereo Float32 frames = 3,840 bytes (10 ms at 48 kHz), well within localhost UDP MTU.
        // 4-byte header ('B', 'A', seqHi, seqLo) guarantees 4-byte Float32 alignment.
        let maxBytesPerPacket = 3_840
        var offset = 0
        while offset < stereoFloatData.count {
            let remaining = stereoFloatData.count - offset
            let chunkLen = min(remaining, maxBytesPerPacket) & ~7 // whole stereo Float32 frames (8 B)
            guard chunkLen > 0 else { break }
            let seq = audioPacketSeq
            audioPacketSeq &+= 1

            var packet = Data(capacity: 4 + chunkLen)
            packet.append(0x42) // 'B'
            packet.append(0x41) // 'A'
            packet.append(UInt8((seq >> 8) & 0xFF))
            packet.append(UInt8(seq & 0xFF))
            packet.append(stereoFloatData[offset..<(offset + chunkLen)])
            conn.send(content: packet, completion: .idempotent)
            offset += chunkLen
        }
    }

    private static func scaledDimensions(width: Int, height: Int, maxLongEdge: Int) -> (Int, Int) {
        guard width > 0, height > 0 else { return (720, 1280) }
        let longEdge = max(width, height)
        if longEdge <= maxLongEdge {
            return (width & ~1, height & ~1)
        }
        let scale = Double(maxLongEdge) / Double(longEdge)
        let w = max(320, Int((Double(width) * scale).rounded()) & ~1)
        let h = max(240, Int((Double(height) * scale).rounded()) & ~1)
        return (w, h)
    }

    /// Safely extracts `.audioApp` PCM using `CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer`
    /// (handling non-contiguous CMBlockBuffers, big/little endian, interleaved/non-interleaved,
    /// mono/stereo) and continuously resamples to 48 kHz stereo interleaved Float32 via `AVAudioConverter`.
    private func extractResampled48kStereoFloat32Locked(from sampleBuffer: CMSampleBuffer) -> Data? {
        guard let formatDesc = CMSampleBufferGetFormatDescription(sampleBuffer),
              let asbdPtr = CMAudioFormatDescriptionGetStreamBasicDescription(formatDesc) else {
            return nil
        }
        let asbd = asbdPtr.pointee
        guard asbd.mFormatID == kAudioFormatLinearPCM, asbd.mSampleRate > 0 else {
            return nil
        }
        let frameCount = CMSampleBufferGetNumSamples(sampleBuffer)
        guard frameCount > 0 else { return nil }

        // Query exact AudioBufferList byte size first (handles multi-buffer non-interleaved layouts).
        var bufferListSizeNeeded = 0
        CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(
            sampleBuffer,
            bufferListSizeNeededOut: &bufferListSizeNeeded,
            bufferListOut: nil,
            bufferListSize: 0,
            blockBufferAllocator: nil,
            blockBufferMemoryAllocator: nil,
            flags: 0,
            blockBufferOut: nil
        )
        guard bufferListSizeNeeded > 0 else { return nil }

        let rawABL = UnsafeMutableRawPointer.allocate(
            byteCount: bufferListSizeNeeded,
            alignment: MemoryLayout<AudioBufferList>.alignment
        )
        defer { rawABL.deallocate() }
        let ablPtr = rawABL.bindMemory(to: AudioBufferList.self, capacity: 1)

        var retainedBlockBuffer: CMBlockBuffer?
        let status = CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(
            sampleBuffer,
            bufferListSizeNeededOut: nil,
            bufferListOut: ablPtr,
            bufferListSize: bufferListSizeNeeded,
            blockBufferAllocator: kCFAllocatorDefault,
            blockBufferMemoryAllocator: kCFAllocatorDefault,
            flags: kCMSampleBufferFlag_AudioBufferList_Assure16ByteAlignment,
            blockBufferOut: &retainedBlockBuffer
        )
        guard status == noErr else { return nil }
        _ = retainedBlockBuffer // Keep backing CMBlockBuffer alive until copy finishes.

        let buffers = UnsafeMutableAudioBufferListPointer(ablPtr)
        guard !buffers.isEmpty else { return nil }

        let channels = max(1, Int(asbd.mChannelsPerFrame))
        let isFloat = (asbd.mFormatFlags & kAudioFormatFlagIsFloat) != 0
        let isBigEndian = (asbd.mFormatFlags & kAudioFormatFlagIsBigEndian) != 0
        let isNonInterleaved = (asbd.mFormatFlags & kAudioFormatFlagIsNonInterleaved) != 0
        let bits = Int(asbd.mBitsPerChannel)

        var stereoSource = [Float](repeating: 0, count: frameCount * 2)

        if !isFloat && bits == 16 {
            let inv: Float = 1.0 / 32767.0
            if isNonInterleaved {
                guard let ptrL = buffers[0].mData?.assumingMemoryBound(to: UInt16.self) else { return nil }
                let countL = Int(buffers[0].mDataByteSize) / 2
                let ptrR = (buffers.count >= 2) ? buffers[1].mData?.assumingMemoryBound(to: UInt16.self) : ptrL
                let countR = (buffers.count >= 2) ? Int(buffers[1].mDataByteSize) / 2 : countL
                let n = min(frameCount, min(countL, countR))
                guard n > 0 else { return nil }
                for f in 0..<n {
                    let rawL = ptrL[f]
                    let i16L = Int16(bitPattern: isBigEndian ? UInt16(bigEndian: rawL) : UInt16(littleEndian: rawL))
                    let rawR = ptrR?[f] ?? rawL
                    let i16R = Int16(bitPattern: isBigEndian ? UInt16(bigEndian: rawR) : UInt16(littleEndian: rawR))
                    stereoSource[f * 2] = max(-1.0, min(1.0, Float(i16L) * inv))
                    stereoSource[f * 2 + 1] = max(-1.0, min(1.0, Float(i16R) * inv))
                }
            } else {
                guard let ptr = buffers[0].mData?.assumingMemoryBound(to: UInt16.self) else { return nil }
                let availFrames = Int(buffers[0].mDataByteSize) / (2 * channels)
                let n = min(frameCount, availFrames)
                guard n > 0 else { return nil }
                for f in 0..<n {
                    let rawL = ptr[f * channels]
                    let i16L = Int16(bitPattern: isBigEndian ? UInt16(bigEndian: rawL) : UInt16(littleEndian: rawL))
                    let l = max(-1.0, min(1.0, Float(i16L) * inv))
                    let r: Float
                    if channels >= 2 {
                        let rawR = ptr[f * channels + 1]
                        let i16R = Int16(bitPattern: isBigEndian ? UInt16(bigEndian: rawR) : UInt16(littleEndian: rawR))
                        r = max(-1.0, min(1.0, Float(i16R) * inv))
                    } else {
                        r = l
                    }
                    stereoSource[f * 2] = l
                    stereoSource[f * 2 + 1] = r
                }
            }
        } else if isFloat && bits == 32 {
            if isNonInterleaved {
                guard let ptrL = buffers[0].mData?.assumingMemoryBound(to: Float.self) else { return nil }
                let countL = Int(buffers[0].mDataByteSize) / 4
                let ptrR = (buffers.count >= 2) ? buffers[1].mData?.assumingMemoryBound(to: Float.self) : ptrL
                let countR = (buffers.count >= 2) ? Int(buffers[1].mDataByteSize) / 4 : countL
                let n = min(frameCount, min(countL, countR))
                guard n > 0 else { return nil }
                for f in 0..<n {
                    stereoSource[f * 2] = max(-1.0, min(1.0, ptrL[f]))
                    stereoSource[f * 2 + 1] = max(-1.0, min(1.0, ptrR?[f] ?? ptrL[f]))
                }
            } else {
                guard let ptr = buffers[0].mData?.assumingMemoryBound(to: Float.self) else { return nil }
                let availFrames = Int(buffers[0].mDataByteSize) / (4 * channels)
                let n = min(frameCount, availFrames)
                guard n > 0 else { return nil }
                for f in 0..<n {
                    let l = max(-1.0, min(1.0, ptr[f * channels]))
                    let r = channels >= 2 ? max(-1.0, min(1.0, ptr[f * channels + 1])) : l
                    stereoSource[f * 2] = l
                    stereoSource[f * 2 + 1] = r
                }
            }
        } else {
            return nil
        }

        // Fast path: already 48 kHz!
        if abs(asbd.mSampleRate - 48_000.0) <= 1.0 {
            return stereoSource.withUnsafeBufferPointer { Data(buffer: $0) }
        }

        // Continuous CoreAudio resampling (e.g. 44.1 kHz -> 48.0 kHz) preserving filter state across buffers.
        guard let srcFormat = AVAudioFormat(
            commonFormat: .pcmFormatFloat32,
            sampleRate: asbd.mSampleRate,
            channels: 2,
            interleaved: true
        ),
        let dstFormat = AVAudioFormat(
            commonFormat: .pcmFormatFloat32,
            sampleRate: 48_000.0,
            channels: 2,
            interleaved: true
        ) else {
            return stereoSource.withUnsafeBufferPointer { Data(buffer: $0) }
        }

        if audioConverter == nil || abs(audioConverterSourceRate - asbd.mSampleRate) > 1.0 {
            audioConverter = AVAudioConverter(from: srcFormat, to: dstFormat)
            audioConverter?.sampleRateConverterQuality = AVAudioQuality.high.rawValue
            audioConverterSourceRate = asbd.mSampleRate
        }
        guard let converter = audioConverter,
              let inBuffer = AVAudioPCMBuffer(
                pcmFormat: srcFormat,
                frameCapacity: AVAudioFrameCount(frameCount)
              ) else {
            return nil
        }
        inBuffer.frameLength = AVAudioFrameCount(frameCount)
        if let inPtr = inBuffer.audioBufferList.pointee.mBuffers.mData?.assumingMemoryBound(to: Float.self) {
            stereoSource.withUnsafeBufferPointer { src in
                if let base = src.baseAddress {
                    inPtr.update(from: base, count: frameCount * 2)
                }
            }
        }

        let ratio = 48_000.0 / asbd.mSampleRate
        let outCapacity = AVAudioFrameCount(ceil(Double(frameCount) * ratio)) + 32
        guard let outBuffer = AVAudioPCMBuffer(pcmFormat: dstFormat, frameCapacity: outCapacity) else {
            return nil
        }

        var consumed = false
        var convertError: NSError?
        let convertStatus = converter.convert(to: outBuffer, error: &convertError) { _, outStatus in
            if consumed {
                outStatus.pointee = .noDataNow
                return nil
            }
            consumed = true
            outStatus.pointee = .haveData
            return inBuffer
        }

        guard convertError == nil,
              convertStatus == .haveData || convertStatus == .inputRanDry,
              outBuffer.frameLength > 0,
              let outPtr = outBuffer.audioBufferList.pointee.mBuffers.mData?.assumingMemoryBound(to: Float.self) else {
            return nil
        }
        let outSamples = Int(outBuffer.frameLength) * 2
        return Data(bytes: outPtr, count: outSamples * MemoryLayout<Float>.size)
    }

    private func appendBE<T: FixedWidthInteger>(_ data: inout Data, _ value: T) {
        var be = value.bigEndian
        withUnsafeBytes(of: &be) { bytes in
            data.append(contentsOf: bytes)
        }
    }
}

private let broadcastAnnexBStartCode: [UInt8] = [0x00, 0x00, 0x00, 0x01]

private func broadcastVTCallback(
    outputCallbackRefCon: UnsafeMutableRawPointer?,
    sourceFrameRefCon: UnsafeMutableRawPointer?,
    status: OSStatus,
    infoFlags: VTEncodeInfoFlags,
    sampleBuffer: CMSampleBuffer?
) {
    guard status == noErr,
          let outputCallbackRefCon,
          let sampleBuffer,
          CMSampleBufferDataIsReady(sampleBuffer) else {
        return
    }
    let box = Unmanaged<BroadcastEncoderBox>.fromOpaque(outputCallbackRefCon).takeUnretainedValue()
    guard let onEncoded = box.onEncoded else { return }

    let attachments = CMSampleBufferGetSampleAttachmentsArray(sampleBuffer, createIfNecessary: false) as? [[CFString: Any]]
    let isNotSync = (attachments?.first?[kCMSampleAttachmentKey_NotSync] as? Bool) ?? false
    let isKeyframe = !isNotSync

    var annexB = Data()
    if isKeyframe, let formatDesc = CMSampleBufferGetFormatDescription(sampleBuffer) {
        var spsPtr: UnsafePointer<UInt8>?
        var spsSize: Int = 0
        var ppsPtr: UnsafePointer<UInt8>?
        var ppsSize: Int = 0
        if CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
            formatDesc, parameterSetIndex: 0, parameterSetPointerOut: &spsPtr,
            parameterSetSizeOut: &spsSize, parameterSetCountOut: nil, nalUnitHeaderLengthOut: nil
        ) == noErr, let spsPtr, spsSize > 0 {
            annexB.append(contentsOf: broadcastAnnexBStartCode)
            annexB.append(spsPtr, count: spsSize)
        }
        if CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
            formatDesc, parameterSetIndex: 1, parameterSetPointerOut: &ppsPtr,
            parameterSetSizeOut: &ppsSize, parameterSetCountOut: nil, nalUnitHeaderLengthOut: nil
        ) == noErr, let ppsPtr, ppsSize > 0 {
            annexB.append(contentsOf: broadcastAnnexBStartCode)
            annexB.append(ppsPtr, count: ppsSize)
        }
    }

    guard let blockBuffer = CMSampleBufferGetDataBuffer(sampleBuffer) else { return }
    var totalLength: Int = 0
    var dataPointer: UnsafeMutablePointer<Int8>?
    guard CMBlockBufferGetDataPointer(
        blockBuffer, atOffset: 0, lengthAtOffsetOut: nil,
        totalLengthOut: &totalLength, dataPointerOut: &dataPointer
    ) == kCMBlockBufferNoErr, let dataPointer, totalLength > 4 else { return }

    let rawBytes = UnsafeRawPointer(dataPointer).assumingMemoryBound(to: UInt8.self)
    var offset = 0
    while offset + 4 <= totalLength {
        let nalLen = (Int(rawBytes[offset]) << 24)
            | (Int(rawBytes[offset + 1]) << 16)
            | (Int(rawBytes[offset + 2]) << 8)
            | Int(rawBytes[offset + 3])
        offset += 4
        guard nalLen > 0, offset + nalLen <= totalLength else { break }
        annexB.append(contentsOf: broadcastAnnexBStartCode)
        annexB.append(rawBytes.advanced(by: offset), count: nalLen)
        offset += nalLen
    }

    guard !annexB.isEmpty else { return }
    let pts = CMSampleBufferGetPresentationTimeStamp(sampleBuffer)
    let ptsSec = CMTimeGetSeconds(pts)
    let tsMs = ptsSec.isFinite && ptsSec >= 0 ? UInt32(clamping: Int64(ptsSec * 1000.0)) : 0
    onEncoded(annexB, box.width, box.height, isKeyframe, tsMs)
}

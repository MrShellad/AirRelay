import AVFoundation
import CoreFoundation
import CoreMedia
import CoreVideo
import Foundation
import Network
import os
import ReplayKit
import VideoToolbox

private final class BroadcastEncoderBox {
    var onEncoded: ((Data, Int, Int, Bool, UInt32) -> Void)?
    var width: Int = 720
    var height: Int = 1280
}

private let darwinStopNotificationName = "com.airrelay.ios.broadcast.stop" as CFString

private func darwinBroadcastCallback(
    center: CFNotificationCenter?,
    observer: UnsafeMutableRawPointer?,
    name: CFNotificationName?,
    object: UnsafeRawPointer?,
    userInfo: CFDictionary?
) {
    guard let observer, let name,
          name.rawValue as String == darwinStopNotificationName as String else { return }
    Unmanaged<SampleHandler>.fromOpaque(observer).takeUnretainedValue().handleRemoteStopRequest()
}

final class SampleHandler: RPBroadcastSampleHandler {
    private static let loopbackPort: UInt16 = 48_921
    private static let maxChunkPayload = 1_100
    private static let maxVideoChunks = 256
    private static let targetBitrateBps = 4_000_000
    private static let videoFrameInterval = CMTime(value: 1, timescale: 30)

    private let logger = Logger(subsystem: "com.airrelay.ios", category: "screen-encoder")
    private let workQueue = DispatchQueue(label: "com.airrelay.ios.broadcast.work", qos: .userInitiated)
    // A slot covers packetization and all outstanding sends in the batch. Full slots
    // drop new batches before they can retain more data or delay live media.
    private let videoSendSlots = DispatchSemaphore(value: 2)
    private let audioSendSlots = DispatchSemaphore(value: 4)
    private let captureLock = NSLock()
    private var captureFlags: UInt8 = 0
    private var wantsKeyframe = true

    // Connection state lives on workQueue.
    private var connection: NWConnection?
    private var heartbeatTimer: DispatchSourceTimer?
    private var frameCounter: UInt32 = 0
    private var audioPacketSeq: UInt16 = 0
    private var isStopping = false

    // ReplayKit serializes lifecycle and sample callbacks. Consume its sample buffers
    // before returning from the callback. Only owned audio and encoded video cross queues.
    private var vtSession: VTCompressionSession?
    private var encoderBox: BroadcastEncoderBox?
    private var encodedWidth = 0
    private var encodedHeight = 0
    private var nextVideoPTS = CMTime.invalid
    private var lastVideoPTS = CMTime.invalid
    private var nextEncoderRetry: TimeInterval = 0
    private var audioConverter: AVAudioConverter?
    private var audioConverterSourceRate: Double = 0
    private var resampleInput: AVAudioPCMBuffer?
    private var resampleOutput: AVAudioPCMBuffer?
    private var stereoScratch: [Float] = []
    private var audioBufferListStorage: UnsafeMutableRawPointer?
    private var audioBufferListCapacity = 0

    deinit {
        audioBufferListStorage?.deallocate()
    }

    override func broadcastStarted(withSetupInfo setupInfo: [String: NSObject]?) {
        setCaptureFlags(0)
        CFNotificationCenterAddObserver(
            CFNotificationCenterGetDarwinNotifyCenter(), Unmanaged.passUnretained(self).toOpaque(),
            darwinBroadcastCallback, darwinStopNotificationName, nil, .deliverImmediately
        )
        workQueue.async { [weak self] in
            guard let self, let port = NWEndpoint.Port(rawValue: Self.loopbackPort) else { return }
            self.isStopping = false
            self.frameCounter = 0
            self.audioPacketSeq = 0
            let connection = NWConnection(host: NWEndpoint.Host("127.0.0.1"), port: port, using: .udp)
            connection.start(queue: self.workQueue)
            self.connection = connection
            self.startControlReceiveLoop(on: connection)
            self.startHeartbeatTimer()
        }
    }

    override func broadcastResumed() {
        lastVideoPTS = .invalid
        nextVideoPTS = .invalid
        requestKeyframe()
    }

    override func broadcastFinished() {
        CFNotificationCenterRemoveEveryObserver(
            CFNotificationCenterGetDarwinNotifyCenter(), Unmanaged.passUnretained(self).toOpaque()
        )
        setCaptureFlags(0)
        teardownEncoder()
        audioConverter = nil
        resampleInput = nil
        resampleOutput = nil
        stereoScratch.removeAll()
        workQueue.async { [self] in
            isStopping = true
            setCaptureFlags(0)
            heartbeatTimer?.cancel()
            heartbeatTimer = nil
            connection?.cancel()
            connection = nil
        }
    }

    private func setCaptureFlags(_ flags: UInt8) {
        captureLock.lock()
        if captureFlags & 1 == 0 && flags & 1 != 0 {
            wantsKeyframe = true
        }
        captureFlags = flags
        captureLock.unlock()
    }

    private func captureEnabled(_ flag: UInt8) -> Bool {
        captureLock.lock()
        defer { captureLock.unlock() }
        return captureFlags & flag != 0
    }

    private func requestKeyframe() {
        captureLock.lock()
        wantsKeyframe = true
        captureLock.unlock()
    }

    func handleRemoteStopRequest() {
        workQueue.async { [weak self] in
            guard let self, !self.isStopping else { return }
            self.isStopping = true
            self.setCaptureFlags(0)
            self.heartbeatTimer?.cancel()
            self.heartbeatTimer = nil
            DispatchQueue.main.async {
                let error = NSError(domain: "com.airrelay.ios.broadcast", code: 0, userInfo: [
                    NSLocalizedFailureReasonErrorKey: NSLocalizedString(
                        "AirRelay 已停止采集，屏幕广播已自动结束", comment: "ReplayKit stopped by AirRelay"
                    )
                ])
                self.finishBroadcastWithError(error)
            }
        }
    }

    override func processSampleBuffer(_ sampleBuffer: CMSampleBuffer, with sampleBufferType: RPSampleBufferType) {
        guard captureLock.try() else { return }
        let flags = captureFlags
        captureLock.unlock()
        if flags & 1 == 0 && vtSession != nil {
            teardownEncoder()
        }

        switch sampleBufferType {
        case .video:
            guard flags & 1 != 0, let pixelBuffer = CMSampleBufferGetImageBuffer(sampleBuffer) else { return }
            let pts = CMSampleBufferGetPresentationTimeStamp(sampleBuffer)
            guard pts.isNumeric else { return }
            if lastVideoPTS.isValid && CMTimeCompare(pts, lastVideoPTS) < 0 {
                nextVideoPTS = .invalid
            }
            if nextVideoPTS.isValid && CMTimeCompare(pts, nextVideoPTS) < 0 {
                return
            }
            // Avoid encoding work while both owned output batches are backed up.
            guard videoSendSlots.wait(timeout: .now()) == .success else { return }
            videoSendSlots.signal()
            let deadline = nextVideoPTS
            encodeVideoFrame(pixelBuffer: pixelBuffer, pts: pts)
            lastVideoPTS = pts
            let next = CMTimeAdd(deadline, Self.videoFrameInterval)
            nextVideoPTS = next.isValid && CMTimeCompare(next, pts) > 0
                ? next
                : CMTimeAdd(pts, Self.videoFrameInterval)
        case .audioApp:
            let slots = audioSendSlots
            guard flags & 2 != 0, slots.wait(timeout: .now()) == .success else { return }
            guard let pcmData = extractResampled48kStereoFloat32(from: sampleBuffer) else {
                slots.signal()
                return
            }
            workQueue.async { [weak self] in
                let batch = DispatchGroup()
                self?.sendSystemAudio(pcmData, batch: batch)
                batch.notify(queue: .global(qos: .utility)) { slots.signal() }
            }
        default:
            break
        }
    }

    private func startControlReceiveLoop(on connection: NWConnection) {
        connection.receiveMessage { [weak self] data, _, _, error in
            guard let self, !self.isStopping else { return }
            if let data {
                if data.elementsEqual([0x53, 0x54, 0x4F, 0x50]) {
                    self.handleRemoteStopRequest()
                    return
                } else if data.count == 2, data.first == 0x4D, let flags = data.last {
                    self.setCaptureFlags(flags)
                } else if data.elementsEqual([0x4B, 0x46]) {
                    self.requestKeyframe()
                }
            }
            if error == nil {
                self.startControlReceiveLoop(on: connection)
            }
        }
    }

    private func startHeartbeatTimer() {
        heartbeatTimer?.cancel()
        let timer = DispatchSource.makeTimerSource(queue: workQueue)
        timer.schedule(deadline: .now(), repeating: .milliseconds(800))
        timer.setEventHandler { [weak self] in
            guard let self, !self.isStopping, let connection = self.connection else { return }
            connection.send(content: Data([0x42, 0x48]), completion: .idempotent) // "BH"
        }
        timer.resume()
        heartbeatTimer = timer
    }

    private func encodeVideoFrame(pixelBuffer: CVPixelBuffer, pts: CMTime) {
        let (width, height) = Self.scaledDimensions(
            width: CVPixelBufferGetWidth(pixelBuffer), height: CVPixelBufferGetHeight(pixelBuffer),
            maxLongEdge: 1280
        )
        let sizeChanged = encodedWidth != width || encodedHeight != height
        let now = ProcessInfo.processInfo.systemUptime
        if sizeChanged || (vtSession == nil && now >= nextEncoderRetry) {
            encodedWidth = width
            encodedHeight = height
            nextEncoderRetry = now + 1
            configureEncoder(width: width, height: height)
        }
        guard let session = vtSession else { return }

        captureLock.lock()
        let forceKeyframe = wantsKeyframe
        wantsKeyframe = false
        captureLock.unlock()
        let properties = forceKeyframe ? [kVTEncodeFrameOptionKey_ForceKeyFrame: true] as CFDictionary : nil
        var flagsOut = VTEncodeInfoFlags()
        let status = VTCompressionSessionEncodeFrame(
            session, imageBuffer: pixelBuffer, presentationTimeStamp: pts, duration: Self.videoFrameInterval,
            frameProperties: properties, sourceFrameRefcon: nil, infoFlagsOut: &flagsOut
        )
        if status != noErr || flagsOut.contains(.frameDropped) {
            requestKeyframe()
        }
    }

    private func configureEncoder(width: Int, height: Int) {
        teardownEncoder()

        let box = BroadcastEncoderBox()
        box.width = width
        box.height = height
        box.onEncoded = { [weak self] annexB, width, height, isKeyframe, tsMs in
            self?.enqueueVideo(annexB: annexB, width: width, height: height, isKeyframe: isKeyframe, tsMs: tsMs)
        }

        var created: VTCompressionSession?
        let specification: CFDictionary?
        if #available(iOS 17.4, *) {
            specification = [kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder: true] as CFDictionary
        } else {
            specification = nil
        }
        let status = VTCompressionSessionCreate(
            allocator: kCFAllocatorDefault, width: Int32(width), height: Int32(height),
            codecType: kCMVideoCodecType_H264, encoderSpecification: specification,
            imageBufferAttributes: nil, compressedDataAllocator: nil, outputCallback: broadcastVTCallback,
            refcon: Unmanaged.passUnretained(box).toOpaque(), compressionSessionOut: &created
        )
        guard status == noErr, let session = created else { return }

        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_RealTime, value: kCFBooleanTrue)
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_MaxFrameDelayCount, value: NSNumber(value: 2))
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_AllowFrameReordering, value: kCFBooleanFalse)
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_ProfileLevel, value: kVTProfileLevel_H264_Baseline_AutoLevel)
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_ExpectedFrameRate, value: NSNumber(value: 30))
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_MaxKeyFrameInterval, value: NSNumber(value: 60))
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_AverageBitRate, value: NSNumber(value: Self.targetBitrateBps))
        VTCompressionSessionPrepareToEncodeFrames(session)
        var hardware: Unmanaged<CFTypeRef>?
        if #available(iOS 17.4, *),
           VTSessionCopyProperty(session, key: kVTCompressionPropertyKey_UsingHardwareAcceleratedVideoEncoder,
                                 allocator: kCFAllocatorDefault, valueOut: &hardware) == noErr, let hardware {
            let isHardware = CFEqual(hardware.takeRetainedValue(), kCFBooleanTrue)
            logger.info("Screen hardware encoding: \(isHardware)")
        }

        vtSession = session
        encoderBox = box
        requestKeyframe()
    }

    private func teardownEncoder() {
        if let session = vtSession {
            VTCompressionSessionCompleteFrames(session, untilPresentationTimeStamp: .invalid)
            VTCompressionSessionInvalidate(session)
            vtSession = nil
        }
        encoderBox = nil
        lastVideoPTS = .invalid
        nextVideoPTS = .invalid
    }

    private func enqueueVideo(annexB: Data, width: Int, height: Int, isKeyframe: Bool, tsMs: UInt32) {
        let slots = videoSendSlots
        guard annexB.count <= Self.maxVideoChunks * Self.maxChunkPayload,
              slots.wait(timeout: .now()) == .success else {
            requestKeyframe()
            return
        }
        workQueue.async { [weak self] in
            let batch = DispatchGroup()
            self?.sendVideoAnnexB(
                annexB: annexB, width: width, height: height, isKeyframe: isKeyframe, tsMs: tsMs, batch: batch
            )
            batch.notify(queue: .global(qos: .utility)) { slots.signal() }
        }
    }

    private func sendVideoAnnexB(
        annexB: Data,
        width: Int,
        height: Int,
        isKeyframe: Bool,
        tsMs: UInt32,
        batch: DispatchGroup
    ) {
        guard !isStopping, captureEnabled(1), let conn = connection, !annexB.isEmpty else { return }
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
            batch.enter()
            conn.send(content: packet, completion: .contentProcessed { _ in batch.leave() })
        }
    }

    private func sendSystemAudio(_ stereoFloatData: Data, batch: DispatchGroup) {
        guard !isStopping, captureEnabled(2), let conn = connection, !stereoFloatData.isEmpty else { return }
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
            batch.enter()
            conn.send(content: packet, completion: .contentProcessed { _ in batch.leave() })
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
    private func extractResampled48kStereoFloat32(from sampleBuffer: CMSampleBuffer) -> Data? {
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

        if audioBufferListCapacity < bufferListSizeNeeded {
            audioBufferListStorage?.deallocate()
            audioBufferListStorage = UnsafeMutableRawPointer.allocate(
                byteCount: bufferListSizeNeeded,
                alignment: MemoryLayout<AudioBufferList>.alignment
            )
            audioBufferListCapacity = bufferListSizeNeeded
        }
        guard let rawABL = audioBufferListStorage else { return nil }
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
        defer { withExtendedLifetime(retainedBlockBuffer) {} }

        let buffers = UnsafeMutableAudioBufferListPointer(ablPtr)
        guard !buffers.isEmpty else { return nil }

        let channels = max(1, Int(asbd.mChannelsPerFrame))
        let isFloat = (asbd.mFormatFlags & kAudioFormatFlagIsFloat) != 0
        let isBigEndian = (asbd.mFormatFlags & kAudioFormatFlagIsBigEndian) != 0
        let isNonInterleaved = (asbd.mFormatFlags & kAudioFormatFlagIsNonInterleaved) != 0
        let bits = Int(asbd.mBitsPerChannel)

        let sampleCount = frameCount * 2
        if stereoScratch.count < sampleCount {
            stereoScratch = [Float](repeating: 0, count: sampleCount)
        } else {
            stereoScratch.withUnsafeMutableBufferPointer { scratch in
                scratch.baseAddress?.update(repeating: 0, count: sampleCount)
            }
        }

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
                    stereoScratch[f * 2] = max(-1.0, min(1.0, Float(i16L) * inv))
                    stereoScratch[f * 2 + 1] = max(-1.0, min(1.0, Float(i16R) * inv))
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
                    stereoScratch[f * 2] = l
                    stereoScratch[f * 2 + 1] = r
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
                    stereoScratch[f * 2] = max(-1.0, min(1.0, ptrL[f]))
                    stereoScratch[f * 2 + 1] = max(-1.0, min(1.0, ptrR?[f] ?? ptrL[f]))
                }
            } else {
                guard let ptr = buffers[0].mData?.assumingMemoryBound(to: Float.self) else { return nil }
                let availFrames = Int(buffers[0].mDataByteSize) / (4 * channels)
                let n = min(frameCount, availFrames)
                guard n > 0 else { return nil }
                for f in 0..<n {
                    let l = max(-1.0, min(1.0, ptr[f * channels]))
                    let r = channels >= 2 ? max(-1.0, min(1.0, ptr[f * channels + 1])) : l
                    stereoScratch[f * 2] = l
                    stereoScratch[f * 2 + 1] = r
                }
            }
        } else {
            return nil
        }

        // Fast path: already 48 kHz!
        if abs(asbd.mSampleRate - 48_000.0) <= 1.0 {
            return stereoScratch.withUnsafeBufferPointer { Data(buffer: UnsafeBufferPointer(start: $0.baseAddress, count: sampleCount)) }
        }

        // Continuous CoreAudio resampling (e.g. 44.1 kHz -> 48.0 kHz) preserving filter state across buffers.
        if audioConverter == nil || abs(audioConverterSourceRate - asbd.mSampleRate) > 1.0 {
            guard let sourceFormat = AVAudioFormat(
                commonFormat: .pcmFormatFloat32, sampleRate: asbd.mSampleRate, channels: 2, interleaved: true
            ), let targetFormat = AVAudioFormat(
                commonFormat: .pcmFormatFloat32, sampleRate: 48_000.0, channels: 2, interleaved: true
            ) else { return nil }

            audioConverter = AVAudioConverter(from: sourceFormat, to: targetFormat)
            audioConverter?.sampleRateConverterQuality = AVAudioQuality.high.rawValue
            audioConverterSourceRate = asbd.mSampleRate
            resampleInput = nil
            resampleOutput = nil
        }
        guard let converter = audioConverter else { return nil }
        let inputFrames = AVAudioFrameCount(frameCount)
        let ratio = 48_000.0 / asbd.mSampleRate
        let outputFrames = AVAudioFrameCount(ceil(Double(frameCount) * ratio)) + 32
        if (resampleInput?.frameCapacity ?? 0) < inputFrames {
            resampleInput = AVAudioPCMBuffer(pcmFormat: converter.inputFormat, frameCapacity: inputFrames)
        }
        if (resampleOutput?.frameCapacity ?? 0) < outputFrames {
            resampleOutput = AVAudioPCMBuffer(pcmFormat: converter.outputFormat, frameCapacity: outputFrames)
        }
        guard let inBuffer = resampleInput, let outBuffer = resampleOutput else { return nil }
        inBuffer.frameLength = inputFrames
        outBuffer.frameLength = 0
        guard let inPtr = inBuffer.audioBufferList.pointee.mBuffers.mData?.assumingMemoryBound(to: Float.self)
        else { return nil }
        stereoScratch.withUnsafeBufferPointer { src in
            if let base = src.baseAddress {
                inPtr.update(from: base, count: sampleCount)
            }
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

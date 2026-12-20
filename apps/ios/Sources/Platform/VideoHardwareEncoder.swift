import CoreMedia
import CoreVideo
import Foundation
import VideoToolbox
import os

/// Encoded H.264 Annex-B video access unit emitted by `VideoHardwareEncoder`.
struct EncodedVideoFrame {
    let annexBData: Data
    let width: Int
    let height: Int
    let timestampUs: UInt64
    let isKeyframe: Bool
    let isScreenBroadcast: Bool
}

private final class EncoderCallbackBox {
    var onEncodedFrame: ((EncodedVideoFrame) -> Void)?
    var width: Int = 1280
    var height: Int = 720
    var isScreenBroadcast: Bool = false
}

/// Zero-B-frame real-time hardware H.264 Annex-B encoder built on Apple `VideoToolbox`.
///
/// Decoupling rule:
/// - Lives strictly in `Platform`; never depends on UI or Rust FFI directly.
/// - Runs encoding on a dedicated serial queue so camera/ReplayKit callbacks never block UI.
final class VideoHardwareEncoder {
    private let logger = Logger(subsystem: "com.airrelay.ios", category: "camera-encoder")
    private let encodeQueue = DispatchQueue(
        label: "com.airrelay.ios.video-encode",
        qos: .userInitiated
    )
    // At most three camera buffers may wait for the encoder; old video must not build up.
    private let pendingFrameSlots = DispatchSemaphore(value: 3)
    private var session: VTCompressionSession?
    private var callbackBox: EncoderCallbackBox?
    private var configuredWidth: Int = 0
    private var configuredHeight: Int = 0
    private var configuredFps: Int = 30
    private var configuredBitrateBps: Int = 4_000_000
    private var isScreenBroadcast: Bool = false
    private var nextForceKeyframe: Bool = false
    private var isAcceptingFrames = false

    var onEncodedFrame: ((EncodedVideoFrame) -> Void)?

    deinit {
        teardownLocked()
    }

    func configure(
        width: Int,
        height: Int,
        fps: Int,
        bitrateBps: Int,
        isScreenBroadcast: Bool
    ) {
        encodeQueue.async { [weak self] in
            guard let self else { return }
            self.isAcceptingFrames = true
            self.configureLocked(
                width: max(320, width & ~1),
                height: max(240, height & ~1),
                fps: max(15, min(fps, 60)),
                bitrateBps: max(500_000, min(bitrateBps, 20_000_000)),
                isScreenBroadcast: isScreenBroadcast
            )
        }
    }

    func encode(pixelBuffer: CVPixelBuffer, presentationTime: CMTime) {
        guard pendingFrameSlots.wait(timeout: .now()) == .success else { return }
        let bufferWidth = CVPixelBufferGetWidth(pixelBuffer)
        let bufferHeight = CVPixelBufferGetHeight(pixelBuffer)
        encodeQueue.async { [weak self] in
            defer { self?.pendingFrameSlots.signal() }
            guard let self, self.isAcceptingFrames else { return }
            if self.session == nil
                || self.configuredWidth != bufferWidth
                || self.configuredHeight != bufferHeight {
                self.configureLocked(
                    width: max(320, bufferWidth & ~1),
                    height: max(240, bufferHeight & ~1),
                    fps: self.configuredFps,
                    bitrateBps: self.configuredBitrateBps,
                    isScreenBroadcast: self.isScreenBroadcast
                )
            }
            guard let session = self.session else { return }

            var frameProperties: CFDictionary?
            if self.nextForceKeyframe {
                self.nextForceKeyframe = false
                frameProperties = [kVTEncodeFrameOptionKey_ForceKeyFrame: true as CFBoolean] as CFDictionary
            }

            let duration = CMTime(value: 1, timescale: CMTimeScale(max(1, self.configuredFps)))
            var flagsOut = VTEncodeInfoFlags()
            VTCompressionSessionEncodeFrame(
                session,
                imageBuffer: pixelBuffer,
                presentationTimeStamp: presentationTime,
                duration: duration,
                frameProperties: frameProperties,
                sourceFrameRefcon: nil,
                infoFlagsOut: &flagsOut
            )
        }
    }

    func forceKeyFrame() {
        encodeQueue.async { [weak self] in
            self?.nextForceKeyframe = true
        }
    }

    func stop() {
        encodeQueue.async { [weak self] in
            guard let self else { return }
            self.isAcceptingFrames = false
            self.teardownLocked()
        }
    }

    private func configureLocked(
        width: Int,
        height: Int,
        fps: Int,
        bitrateBps: Int,
        isScreenBroadcast: Bool
    ) {
        teardownLocked()

        let box = EncoderCallbackBox()
        box.onEncodedFrame = onEncodedFrame
        box.width = width
        box.height = height
        box.isScreenBroadcast = isScreenBroadcast

        var created: VTCompressionSession?
        let specification: CFDictionary?
        if #available(iOS 17.4, *) {
            specification = [kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder: true] as CFDictionary
        } else {
            specification = nil
        }
        let status = VTCompressionSessionCreate(
            allocator: kCFAllocatorDefault,
            width: Int32(width),
            height: Int32(height),
            codecType: kCMVideoCodecType_H264,
            encoderSpecification: specification,
            imageBufferAttributes: nil,
            compressedDataAllocator: nil,
            outputCallback: videoToolboxOutputCallback,
            refcon: Unmanaged.passUnretained(box).toOpaque(),
            compressionSessionOut: &created
        )
        guard status == noErr, let session = created else {
            return
        }

        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_RealTime, value: kCFBooleanTrue)
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_MaxFrameDelayCount, value: NSNumber(value: 2))
        VTSessionSetProperty(session, key: kVTCompressionPropertyKey_AllowFrameReordering, value: kCFBooleanFalse)
        VTSessionSetProperty(
            session,
            key: kVTCompressionPropertyKey_ProfileLevel,
            value: kVTProfileLevel_H264_Main_AutoLevel
        )
        VTSessionSetProperty(
            session,
            key: kVTCompressionPropertyKey_ExpectedFrameRate,
            value: NSNumber(value: fps)
        )
        VTSessionSetProperty(
            session,
            key: kVTCompressionPropertyKey_MaxKeyFrameInterval,
            value: NSNumber(value: max(15, fps * 3 / 2))
        )
        VTSessionSetProperty(
            session,
            key: kVTCompressionPropertyKey_MaxKeyFrameIntervalDuration,
            value: NSNumber(value: 1.5)
        )
        VTSessionSetProperty(
            session,
            key: kVTCompressionPropertyKey_AverageBitRate,
            value: NSNumber(value: bitrateBps)
        )
        // Tight 1.15x peak ceiling prevents 11+ Mbps Wi-Fi bursts while keeping crisp motion detail.
        let bytesPerSecond = max(64_000, (bitrateBps / 8) * 115 / 100)
        let limits: [NSNumber] = [NSNumber(value: bytesPerSecond), NSNumber(value: 1)]
        VTSessionSetProperty(
            session,
            key: kVTCompressionPropertyKey_DataRateLimits,
            value: limits as CFArray
        )

        VTCompressionSessionPrepareToEncodeFrames(session)
        var hardware: Unmanaged<CFTypeRef>?
        if #available(iOS 17.4, *),
           VTSessionCopyProperty(session, key: kVTCompressionPropertyKey_UsingHardwareAcceleratedVideoEncoder,
                                 allocator: kCFAllocatorDefault, valueOut: &hardware) == noErr, let hardware {
            let isHardware = CFEqual(hardware.takeRetainedValue(), kCFBooleanTrue)
            logger.info("Camera hardware encoding: \(isHardware)")
        }

        self.session = session
        self.callbackBox = box
        self.configuredWidth = width
        self.configuredHeight = height
        self.configuredFps = fps
        self.configuredBitrateBps = bitrateBps
        self.isScreenBroadcast = isScreenBroadcast
        self.nextForceKeyframe = true
    }

    private func teardownLocked() {
        if let session {
            VTCompressionSessionCompleteFrames(session, untilPresentationTimeStamp: .invalid)
            VTCompressionSessionInvalidate(session)
            self.session = nil
        }
        callbackBox = nil
    }
}

private let annexBStartCode: [UInt8] = [0x00, 0x00, 0x00, 0x01]

private func videoToolboxOutputCallback(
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

    let box = Unmanaged<EncoderCallbackBox>.fromOpaque(outputCallbackRefCon).takeUnretainedValue()
    guard let handler = box.onEncodedFrame else { return }

    let attachments = CMSampleBufferGetSampleAttachmentsArray(sampleBuffer, createIfNecessary: false) as? [[CFString: Any]]
    let isNotSync = (attachments?.first?[kCMSampleAttachmentKey_NotSync] as? Bool) ?? false
    let isKeyframe = !isNotSync

    var annexB = Data()

    if isKeyframe, let formatDesc = CMSampleBufferGetFormatDescription(sampleBuffer) {
        var spsPtr: UnsafePointer<UInt8>?
        var spsSize: Int = 0
        var ppsPtr: UnsafePointer<UInt8>?
        var ppsSize: Int = 0

        let spsStatus = CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
            formatDesc,
            parameterSetIndex: 0,
            parameterSetPointerOut: &spsPtr,
            parameterSetSizeOut: &spsSize,
            parameterSetCountOut: nil,
            nalUnitHeaderLengthOut: nil
        )
        let ppsStatus = CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
            formatDesc,
            parameterSetIndex: 1,
            parameterSetPointerOut: &ppsPtr,
            parameterSetSizeOut: &ppsSize,
            parameterSetCountOut: nil,
            nalUnitHeaderLengthOut: nil
        )
        if spsStatus == noErr, let spsPtr, spsSize > 0 {
            annexB.append(contentsOf: annexBStartCode)
            annexB.append(spsPtr, count: spsSize)
        }
        if ppsStatus == noErr, let ppsPtr, ppsSize > 0 {
            annexB.append(contentsOf: annexBStartCode)
            annexB.append(ppsPtr, count: ppsSize)
        }
    }

    guard let blockBuffer = CMSampleBufferGetDataBuffer(sampleBuffer) else { return }
    var totalLength: Int = 0
    var dataPointer: UnsafeMutablePointer<Int8>?
    let ptrStatus = CMBlockBufferGetDataPointer(
        blockBuffer,
        atOffset: 0,
        lengthAtOffsetOut: nil,
        totalLengthOut: &totalLength,
        dataPointerOut: &dataPointer
    )
    guard ptrStatus == kCMBlockBufferNoErr, let dataPointer, totalLength > 4 else { return }

    let rawBytes = UnsafeRawPointer(dataPointer).assumingMemoryBound(to: UInt8.self)
    var offset = 0
    while offset + 4 <= totalLength {
        let nalLen = (Int(rawBytes[offset]) << 24)
            | (Int(rawBytes[offset + 1]) << 16)
            | (Int(rawBytes[offset + 2]) << 8)
            | Int(rawBytes[offset + 3])
        offset += 4
        guard nalLen > 0, offset + nalLen <= totalLength else { break }
        annexB.append(contentsOf: annexBStartCode)
        annexB.append(rawBytes.advanced(by: offset), count: nalLen)
        offset += nalLen
    }

    guard !annexB.isEmpty else { return }

    let pts = CMSampleBufferGetPresentationTimeStamp(sampleBuffer)
    let ptsSeconds = CMTimeGetSeconds(pts)
    let timestampUs: UInt64 = ptsSeconds.isFinite && ptsSeconds >= 0
        ? UInt64(ptsSeconds * 1_000_000.0)
        : UInt64(CFAbsoluteTimeGetCurrent() * 1_000_000.0)

    handler(
        EncodedVideoFrame(
            annexBData: annexB,
            width: box.width,
            height: box.height,
            timestampUs: timestampUs,
            isKeyframe: isKeyframe,
            isScreenBroadcast: box.isScreenBroadcast
        )
    )
}

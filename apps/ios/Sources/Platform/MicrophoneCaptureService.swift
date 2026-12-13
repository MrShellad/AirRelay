import AVFoundation
import Foundation

enum MicrophoneCaptureError: LocalizedError {
    case invalidInputFormat
    case converterInitFailed
    case audioSessionFailed(String)
    case engineStartFailed(String)

    var errorDescription: String? {
        switch self {
        case .invalidInputFormat:
            return "当前麦克风输入格式不可用（采样率为 0）"
        case .converterInitFailed:
            return "无法初始化 48 kHz 立体声音频格式转换器"
        case .audioSessionFailed(let detail):
            return "配置 iOS 音频会话失败：\(detail)"
        case .engineStartFailed(let detail):
            return "启动麦克风采集失败：\(detail)"
        }
    }
}

/// Native iOS microphone capture adapter normalizing hardware input to 48 kHz interleaved stereo Float32.
///
/// Decoupling rule:
/// - Never imports `AirRelayCoreFFI`, touches UI state, or performs network I/O.
/// - Delivers normalized PCM frames via a non-blocking closure to the application coordinator/bridge.
final class MicrophoneCaptureService {
    typealias SamplesHandler = (UnsafePointer<Float>, Int) -> Void

    private static let targetSampleRate: Double = 48_000
    private static let targetChannels: AVAudioChannelCount = 2
    private static let preferredBufferSeconds: TimeInterval = 0.005

    private let engine = AVAudioEngine()
    private var isRunning = false
    private var samplesHandler: SamplesHandler?
    private var interruptionObserver: NSObjectProtocol?
    private var routeChangeObserver: NSObjectProtocol?

    var onInterrupted: ((String) -> Void)?

    deinit {
        stop()
    }

    func start(onSamples: @escaping SamplesHandler) throws {
        stop()

        let session = AVAudioSession.sharedInstance()
        do {
            try session.setCategory(
                .playAndRecord,
                mode: .measurement,
                options: [.allowBluetooth, .defaultToSpeaker, .mixWithOthers]
            )
            try session.setPreferredSampleRate(Self.targetSampleRate)
            try session.setPreferredIOBufferDuration(Self.preferredBufferSeconds)
            try session.setActive(true, options: [])
        } catch {
            throw MicrophoneCaptureError.audioSessionFailed(error.localizedDescription)
        }

        let inputNode = engine.inputNode
        let inputFormat = inputNode.outputFormat(forBus: 0)
        guard inputFormat.sampleRate > 0, inputFormat.channelCount > 0 else {
            throw MicrophoneCaptureError.invalidInputFormat
        }

        guard let targetFormat = AVAudioFormat(
            commonFormat: .pcmFormatFloat32,
            sampleRate: Self.targetSampleRate,
            channels: Self.targetChannels,
            interleaved: true
        ) else {
            throw MicrophoneCaptureError.converterInitFailed
        }

        guard let converter = AVAudioConverter(from: inputFormat, to: targetFormat) else {
            throw MicrophoneCaptureError.converterInitFailed
        }
        if inputFormat.channelCount == 1 {
            // Duplicate mono built-in iPhone mic evenly across L and R channels.
            converter.channelMap = [NSNumber(value: 0), NSNumber(value: 0)]
        }

        self.samplesHandler = onSamples
        let sampleRateRatio = Self.targetSampleRate / inputFormat.sampleRate

        inputNode.installTap(onBus: 0, bufferSize: 240, format: inputFormat) {
            [weak self] inputBuffer, _ in
            guard let self, let handler = self.samplesHandler else { return }
            guard inputBuffer.frameLength > 0 else { return }

            let estimatedFrames = AVAudioFrameCount(
                ceil(Double(inputBuffer.frameLength) * sampleRateRatio) + 32
            )
            guard let outputBuffer = AVAudioPCMBuffer(
                pcmFormat: targetFormat,
                frameCapacity: max(estimatedFrames, 256)
            ) else {
                return
            }

            var hasSuppliedInput = false
            var convertError: NSError?
            let status = converter.convert(to: outputBuffer, error: &convertError) { _, outStatus in
                if hasSuppliedInput {
                    outStatus.pointee = .noDataNow
                    return nil
                }
                hasSuppliedInput = true
                outStatus.pointee = .haveData
                return inputBuffer
            }

            guard convertError == nil,
                  status == .haveData || status == .inputRanDry,
                  outputBuffer.frameLength > 0 else {
                return
            }

            let audioBufferList = outputBuffer.audioBufferList.pointee
            let mBuffer = audioBufferList.mBuffers
            let sampleCount = Int(outputBuffer.frameLength) * Int(Self.targetChannels)
            guard let rawData = mBuffer.mData,
                  Int(mBuffer.mDataByteSize) >= sampleCount * MemoryLayout<Float>.size else {
                return
            }
            let floatPtr = rawData.assumingMemoryBound(to: Float.self)
            handler(floatPtr, sampleCount)
        }

        engine.prepare()
        do {
            try engine.start()
        } catch {
            inputNode.removeTap(onBus: 0)
            self.samplesHandler = nil
            throw MicrophoneCaptureError.engineStartFailed(error.localizedDescription)
        }

        isRunning = true
        installAudioSessionObservers()
    }

    func stop() {
        removeAudioSessionObservers()
        if isRunning {
            engine.inputNode.removeTap(onBus: 0)
            engine.stop()
            isRunning = false
        }
        samplesHandler = nil
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }

    private func installAudioSessionObservers() {
        let center = NotificationCenter.default
        interruptionObserver = center.addObserver(
            forName: AVAudioSession.interruptionNotification,
            object: AVAudioSession.sharedInstance(),
            queue: .main
        ) { [weak self] notification in
            guard let self else { return }
            guard let userInfo = notification.userInfo,
                  let rawType = userInfo[AVAudioSessionInterruptionTypeKey] as? UInt,
                  let type = AVAudioSession.InterruptionType(rawValue: rawType) else {
                return
            }
            if type == .began {
                self.stop()
                self.onInterrupted?("系统中断了麦克风采集（例如来电或录音占用），已停止推流")
            }
        }

        routeChangeObserver = center.addObserver(
            forName: AVAudioSession.routeChangeNotification,
            object: AVAudioSession.sharedInstance(),
            queue: .main
        ) { [weak self] notification in
            guard let self else { return }
            guard let userInfo = notification.userInfo,
                  let rawReason = userInfo[AVAudioSessionRouteChangeReasonKey] as? UInt,
                  let reason = AVAudioSession.RouteChangeReason(rawValue: rawReason) else {
                return
            }
            if reason == .oldDeviceUnavailable {
                self.stop()
                self.onInterrupted?("外接音频输入设备已断开，已停止麦克风推流")
            }
        }
    }

    private func removeAudioSessionObservers() {
        let center = NotificationCenter.default
        if let interruptionObserver {
            center.removeObserver(interruptionObserver)
            self.interruptionObserver = nil
        }
        if let routeChangeObserver {
            center.removeObserver(routeChangeObserver)
            self.routeChangeObserver = nil
        }
    }
}

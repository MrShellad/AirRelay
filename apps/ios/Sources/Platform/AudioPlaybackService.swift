import AudioToolbox
import AVFoundation
import Foundation

/// Live diagnostics for the PC-to-iPhone CoreAudio output unit (helps isolate UI lag or underruns).
struct AudioPlaybackDiagnostics: Equatable {
    let running: Bool
    let callbackCount: UInt64
    let nonSilentCallbacks: UInt64
    let lastFrameCount: Int
    let startDurationMs: Int

    static let idle = AudioPlaybackDiagnostics(
        running: false,
        callbackCount: 0,
        nonSilentCallbacks: 0,
        lastFrameCount: 0,
        startDurationMs: 0
    )
}

/// Port boundary for playing back 48 kHz stereo audio received from a paired PC on iOS.
protocol AudioReceivePlaybackPort: AnyObject {
    typealias PullSamplesHandler = @Sendable (UnsafeMutablePointer<Float>, Int) -> Int

    var isRunning: Bool { get }
    func diagnosticsSnapshot() -> AudioPlaybackDiagnostics
    func resetDiagnostics()
    func start(
        sessionProfile: AudioSessionProfile,
        outputPreference: AudioOutputRoutePreference,
        pullSamples: @escaping PullSamplesHandler
    ) throws
    func stop(deactivateSession: Bool)
}

enum AudioPlaybackError: LocalizedError {
    case componentNotFound
    case audioUnitFailed(stage: String, status: OSStatus)

    var errorDescription: String? {
        switch self {
        case .componentNotFound:
            return NSLocalizedString("未找到 iOS RemoteIO 音频输出单元", comment: "")
        case .audioUnitFailed(let stage, let status):
            return String.localizedStringWithFormat(
                NSLocalizedString("初始化 PC 音频播放失败（%@, OSStatus %d）", comment: ""), stage, status
            )
        }
    }
}

private final class RemoteIOPlaybackState {
    let pullSamples: AudioReceivePlaybackPort.PullSamplesHandler
    var callbackCount: UInt64 = 0
    var nonSilentCallbacks: UInt64 = 0
    var lastFrameCount: Int = 0

    init(pullSamples: @escaping AudioReceivePlaybackPort.PullSamplesHandler) {
        self.pullSamples = pullSamples
    }
}

/// Real-time CoreAudio output render callback pulling interleaved 48 kHz stereo Float32 PC audio.
/// Performs ZERO heap allocations and ZERO blocking network/UI operations.
private func remoteIOOutputCallback(
    inRefCon: UnsafeMutableRawPointer,
    ioActionFlags: UnsafeMutablePointer<AudioUnitRenderActionFlags>,
    inTimeStamp: UnsafePointer<AudioTimeStamp>,
    inBusNumber: UInt32,
    inNumberFrames: UInt32,
    ioData: UnsafeMutablePointer<AudioBufferList>?
) -> OSStatus {
    guard let ioData else { return noErr }
    let state = Unmanaged<RemoteIOPlaybackState>.fromOpaque(inRefCon).takeUnretainedValue()
    let bufferList = UnsafeMutableAudioBufferListPointer(ioData)
    let sampleCount = Int(inNumberFrames) * 2
    guard let firstBuffer = bufferList.first,
          let rawData = firstBuffer.mData,
          Int(firstBuffer.mDataByteSize) >= sampleCount * MemoryLayout<Float>.size else {
        return noErr
    }
    let floatPtr = rawData.assumingMemoryBound(to: Float.self)
    let pulled = state.pullSamples(floatPtr, sampleCount)
    state.callbackCount &+= 1
    state.lastFrameCount = Int(inNumberFrames)
    if pulled > 0 {
        state.nonSilentCallbacks &+= 1
    }
    return noErr
}

/// Low-latency CoreAudio `RemoteIO` output adapter for playing PC-to-iPhone audio streams.
final class AudioPlaybackService: AudioReceivePlaybackPort {
    private static let targetSampleRate: Double = 48_000

    private let stateLock = NSLock()
    private var audioUnit: AudioComponentInstance?
    private var playbackState: RemoteIOPlaybackState?
    private var lastStartDurationMs: Int = 0

    var isRunning: Bool {
        stateLock.lock()
        defer { stateLock.unlock() }
        return audioUnit != nil
    }

    deinit {
        stop(deactivateSession: false)
    }

    func diagnosticsSnapshot() -> AudioPlaybackDiagnostics {
        stateLock.lock()
        let running = audioUnit != nil
        let state = playbackState
        let startMs = lastStartDurationMs
        stateLock.unlock()

        guard running, let state else {
            return .idle
        }
        return AudioPlaybackDiagnostics(
            running: true,
            callbackCount: state.callbackCount,
            nonSilentCallbacks: state.nonSilentCallbacks,
            lastFrameCount: state.lastFrameCount,
            startDurationMs: startMs
        )
    }

    func resetDiagnostics() {
        stateLock.lock()
        if let state = playbackState {
            state.callbackCount = 0
            state.nonSilentCallbacks = 0
        }
        stateLock.unlock()
    }

    func start(
        sessionProfile: AudioSessionProfile,
        outputPreference: AudioOutputRoutePreference,
        pullSamples: @escaping PullSamplesHandler
    ) throws {
        let startTime = CFAbsoluteTimeGetCurrent()
        stop(deactivateSession: false)
        try MicrophoneCaptureService.configureAudioSession(
            profile: sessionProfile,
            activate: true,
            outputPreference: outputPreference
        )

        var desc = AudioComponentDescription(
            componentType: kAudioUnitType_Output,
            componentSubType: kAudioUnitSubType_RemoteIO,
            componentManufacturer: kAudioUnitManufacturer_Apple,
            componentFlags: 0,
            componentFlagsMask: 0
        )
        guard let component = AudioComponentFindNext(nil, &desc) else {
            throw AudioPlaybackError.componentNotFound
        }

        var unit: AudioComponentInstance?
        let newStatus = AudioComponentInstanceNew(component, &unit)
        guard newStatus == noErr, let au = unit else {
            throw AudioPlaybackError.audioUnitFailed(stage: "InstanceNew", status: newStatus)
        }

        do {
            var enableOutput: UInt32 = 1
            try checkStatus(
                AudioUnitSetProperty(
                    au,
                    kAudioOutputUnitProperty_EnableIO,
                    kAudioUnitScope_Output,
                    0,
                    &enableOutput,
                    UInt32(MemoryLayout<UInt32>.size)
                ),
                stage: "EnableOutput"
            )

            var disableInput: UInt32 = 0
            try checkStatus(
                AudioUnitSetProperty(
                    au,
                    kAudioOutputUnitProperty_EnableIO,
                    kAudioUnitScope_Input,
                    1,
                    &disableInput,
                    UInt32(MemoryLayout<UInt32>.size)
                ),
                stage: "DisableInput"
            )

            var asbd = AudioStreamBasicDescription(
                mSampleRate: Self.targetSampleRate,
                mFormatID: kAudioFormatLinearPCM,
                mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked,
                mBytesPerPacket: 8,
                mFramesPerPacket: 1,
                mBytesPerFrame: 8,
                mChannelsPerFrame: 2,
                mBitsPerChannel: 32,
                mReserved: 0
            )
            try checkStatus(
                AudioUnitSetProperty(
                    au,
                    kAudioUnitProperty_StreamFormat,
                    kAudioUnitScope_Input,
                    0,
                    &asbd,
                    UInt32(MemoryLayout<AudioStreamBasicDescription>.size)
                ),
                stage: "StreamFormat"
            )

            let state = RemoteIOPlaybackState(pullSamples: pullSamples)
            var callbackStruct = AURenderCallbackStruct(
                inputProc: remoteIOOutputCallback,
                inputProcRefCon: Unmanaged.passUnretained(state).toOpaque()
            )
            try checkStatus(
                AudioUnitSetProperty(
                    au,
                    kAudioUnitProperty_SetRenderCallback,
                    kAudioUnitScope_Input,
                    0,
                    &callbackStruct,
                    UInt32(MemoryLayout<AURenderCallbackStruct>.size)
                ),
                stage: "SetRenderCallback"
            )

            try checkStatus(AudioUnitInitialize(au), stage: "Initialize")
            try checkStatus(AudioOutputUnitStart(au), stage: "Start")

            let elapsedMs = Int((CFAbsoluteTimeGetCurrent() - startTime) * 1000.0)
            stateLock.lock()
            self.audioUnit = au
            self.playbackState = state
            self.lastStartDurationMs = elapsedMs
            stateLock.unlock()
        } catch {
            AudioOutputUnitStop(au)
            AudioUnitUninitialize(au)
            AudioComponentInstanceDispose(au)
            throw error
        }
    }

    func stop(deactivateSession: Bool) {
        stateLock.lock()
        let au = audioUnit
        audioUnit = nil
        lastStartDurationMs = 0
        stateLock.unlock()

        if let au {
            AudioOutputUnitStop(au)
            AudioUnitUninitialize(au)
            AudioComponentInstanceDispose(au)
        }
        stateLock.lock()
        playbackState = nil
        stateLock.unlock()

        if deactivateSession {
            try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        }
    }

    private func checkStatus(_ status: OSStatus, stage: String) throws {
        guard status == noErr else {
            throw AudioPlaybackError.audioUnitFailed(stage: stage, status: status)
        }
    }
}

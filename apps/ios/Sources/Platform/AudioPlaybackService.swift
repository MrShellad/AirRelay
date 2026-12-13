import AudioToolbox
import AVFoundation
import Foundation

/// Port boundary for playing back 48 kHz stereo audio received from a paired PC on iOS.
protocol AudioReceivePlaybackPort: AnyObject {
    typealias PullSamplesHandler = (UnsafeMutablePointer<Float>, Int) -> Int

    var isRunning: Bool { get }
    func start(pullSamples: @escaping PullSamplesHandler) throws
    func stop(deactivateSession: Bool)
}

enum AudioPlaybackError: LocalizedError {
    case componentNotFound
    case audioUnitFailed(stage: String, status: OSStatus)

    var errorDescription: String? {
        switch self {
        case .componentNotFound:
            return "未找到 iOS RemoteIO 音频输出单元"
        case .audioUnitFailed(let stage, let status):
            return "初始化 PC 音频播放失败（\(stage), OSStatus \(status)）"
        }
    }
}

private final class RemoteIOPlaybackState {
    let pullSamples: AudioReceivePlaybackPort.PullSamplesHandler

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
    _ = state.pullSamples(floatPtr, sampleCount)
    return noErr
}

/// Low-latency CoreAudio `RemoteIO` output adapter for playing PC-to-iPhone audio streams.
final class AudioPlaybackService: AudioReceivePlaybackPort {
    private static let targetSampleRate: Double = 48_000

    private var audioUnit: AudioComponentInstance?
    private var playbackState: RemoteIOPlaybackState?

    var isRunning: Bool { audioUnit != nil }

    deinit {
        stop(deactivateSession: false)
    }

    func start(pullSamples: @escaping PullSamplesHandler) throws {
        stop(deactivateSession: false)
        try MicrophoneCaptureService.configureSharedDuplexAudioSession(activate: true)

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

            self.audioUnit = au
            self.playbackState = state
        } catch {
            AudioOutputUnitStop(au)
            AudioUnitUninitialize(au)
            AudioComponentInstanceDispose(au)
            throw error
        }
    }

    func stop(deactivateSession: Bool) {
        if let au = audioUnit {
            AudioOutputUnitStop(au)
            AudioUnitUninitialize(au)
            AudioComponentInstanceDispose(au)
            audioUnit = nil
        }
        playbackState = nil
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

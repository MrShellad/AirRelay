import AudioToolbox
import AVFoundation
import Foundation

enum MicrophoneCaptureError: LocalizedError {
    case componentNotFound
    case audioSessionFailed(String)
    case audioUnitFailed(stage: String, status: OSStatus)

    var errorDescription: String? {
        switch self {
        case .componentNotFound:
            return "未找到 iOS RemoteIO 音频采集单元"
        case .audioSessionFailed(let detail):
            return "配置 iOS 音频会话失败：\(detail)"
        case .audioUnitFailed(let stage, let status):
            return "初始化 RemoteIO 麦克风失败（\(stage), OSStatus \(status)）"
        }
    }
}

/// Real-time capture diagnostics reported from `RemoteIO` to the coordinator/debug view.
struct MicrophoneCaptureDiagnostics: Equatable {
    let backend: String
    let hardwareSampleRateHz: Double
    let hardwareBufferMs: Double
    let callbackCount: UInt64
    let lastFrameCount: Int
    let avgCallbackIntervalMs: Double
    let renderErrors: UInt64

    static let idle = MicrophoneCaptureDiagnostics(
        backend: "RemoteIO (48 kHz)",
        hardwareSampleRateHz: 0,
        hardwareBufferMs: 0,
        callbackCount: 0,
        lastFrameCount: 0,
        avgCallbackIntervalMs: 0,
        renderErrors: 0
    )
}

/// Pre-allocated, zero-malloc state accessed directly inside the real-time `RemoteIO` audio callback.
private final class RemoteIOCaptureState {
    let maxFrames: Int
    let monoBuffer: UnsafeMutablePointer<Float>
    let stereoBuffer: UnsafeMutablePointer<Float>
    let onSamples: MicrophoneCaptureService.SamplesHandler
    var audioUnit: AudioComponentInstance?

    var callbackCount: UInt64 = 0
    var lastFrameCount: Int = 0
    var renderErrors: UInt64 = 0
    var firstCallbackTime: CFAbsoluteTime = 0
    var lastCallbackTime: CFAbsoluteTime = 0
    var inputGain: Float = 1.0
    var isMuted: Bool = false

    init(maxFrames: Int, onSamples: @escaping MicrophoneCaptureService.SamplesHandler) {
        self.maxFrames = maxFrames
        self.monoBuffer = UnsafeMutablePointer<Float>.allocate(capacity: maxFrames)
        self.stereoBuffer = UnsafeMutablePointer<Float>.allocate(capacity: maxFrames * 2)
        self.onSamples = onSamples
    }

    deinit {
        monoBuffer.deallocate()
        stereoBuffer.deallocate()
    }
}

/// C-ABI `AURenderCallback` invoked on CoreAudio's real-time IO thread (~5.33 ms / 256 frames).
/// Performs ZERO heap allocations, ZERO locks, and ZERO UI/network blocking.
private func remoteIOInputCallback(
    inRefCon: UnsafeMutableRawPointer,
    ioActionFlags: UnsafeMutablePointer<AudioUnitRenderActionFlags>,
    inTimeStamp: UnsafePointer<AudioTimeStamp>,
    inBusNumber: UInt32,
    inNumberFrames: UInt32,
    ioData: UnsafeMutablePointer<AudioBufferList>?
) -> OSStatus {
    let state = Unmanaged<RemoteIOCaptureState>.fromOpaque(inRefCon).takeUnretainedValue()
    let frameCount = Int(inNumberFrames)
    guard frameCount > 0, frameCount <= state.maxFrames, let au = state.audioUnit else {
        return noErr
    }

    var bufferList = AudioBufferList(
        mNumberBuffers: 1,
        mBuffers: AudioBuffer(
            mNumberChannels: 1,
            mDataByteSize: UInt32(frameCount * MemoryLayout<Float>.size),
            mData: state.monoBuffer
        )
    )
    let status = AudioUnitRender(au, ioActionFlags, inTimeStamp, 1, inNumberFrames, &bufferList)
    guard status == noErr else {
        state.renderErrors &+= 1
        return status
    }

    let mono = state.monoBuffer
    let stereo = state.stereoBuffer
    let gain: Float = state.isMuted ? 0.0 : state.inputGain
    for i in 0..<frameCount {
        let s = max(-1.0, min(1.0, mono[i] * gain))
        stereo[i * 2] = s
        stereo[i * 2 + 1] = s
    }

    let now = CFAbsoluteTimeGetCurrent()
    if state.callbackCount == 0 {
        state.firstCallbackTime = now
    }
    state.lastCallbackTime = now
    state.callbackCount &+= 1
    state.lastFrameCount = frameCount

    state.onSamples(stereo, frameCount * 2)
    return noErr
}

/// Session profile distinguishing full-power stereo media playback from duplex mic+playback.
enum AudioSessionProfile: Equatable {
    /// Pure `.playback` + `.default`: enables iPhone's full-power dual stereo speakers
    /// (top + bottom Smart Amp loudness identical to Apple Music / YouTube) with zero mic activation.
    case mediaPlayback
    /// `.playAndRecord` + `.default` (NOT `.measurement`, which attenuates built-in speaker by ~18 dB):
    /// enables simultaneous low-latency 48 kHz RemoteIO mic capture and loud speaker/earpiece output.
    case duplexPlayAndRecord
}

/// Low-latency iOS microphone capture adapter built on CoreAudio `RemoteIO` AudioUnit.
///
/// Why `RemoteIO` instead of `AVAudioEngine.installTap`:
/// - `installTap` on iOS batches audio into ~100 ms (~4800 frame) bursts regardless of requested buffer size.
/// - `RemoteIO` delivers continuous ~5.33 ms (256 frame) real-time callbacks at 48 kHz Float32
///   with zero heap allocation on the audio thread and native hardware resampling.
final class MicrophoneCaptureService {
    typealias SamplesHandler = (UnsafePointer<Float>, Int) -> Void

    private static let targetSampleRate: Double = 48_000
    private static let preferredBufferSeconds: TimeInterval = 0.005
    private static let maxFramesPerSlice: Int = 4_096

    private var audioUnit: AudioComponentInstance?
    private var captureState: RemoteIOCaptureState?
    private var pendingInputGain: Float = 1.0
    private var pendingMuted: Bool = false
    private var hardwareSampleRateHz: Double = 0
    private var hardwareBufferMs: Double = 0
    private var preferredPortUID: String?
    private var preferredDataSourceID: Int?
    private var interruptionObserver: NSObjectProtocol?
    private var routeChangeObserver: NSObjectProtocol?

    var onInterrupted: ((String) -> Void)?
    var onInputsChanged: (() -> Void)?

    deinit {
        stop(deactivateSession: false)
    }

    /// Configures the shared `AVAudioSession` for either full-power stereo media playback
    /// (`.playback` + `.default`) or duplex mic+playback (`.playAndRecord` + `.default`).
    ///
    /// Why `.default` instead of `.measurement`:
    /// - Apple's `.measurement` mode disables iPhone's speaker Smart Amp / loudness processing and
    ///   attenuates built-in speaker output by ~15–20 dB.
    /// - CoreAudio `RemoteIO` (unlike `VoiceProcessingIO`) does not apply VoIP AEC/noise-gate in
    ///   `.default` mode, so microphone capture stays clean while speaker output remains loud.
    static func configureAudioSession(
        profile: AudioSessionProfile,
        activate: Bool,
        outputPreference: AudioOutputRoutePreference? = nil
    ) throws {
        let session = AVAudioSession.sharedInstance()
        do {
            switch profile {
            case .mediaPlayback:
                let desiredOptions: AVAudioSession.CategoryOptions = [.mixWithOthers]
                let needsCategoryUpdate =
                    session.category != .playback
                    || session.mode != .default
                    || !session.categoryOptions.contains(.mixWithOthers)
                if needsCategoryUpdate {
                    try session.setCategory(.playback, mode: .default, options: desiredOptions)
                }
            case .duplexPlayAndRecord:
                let desiredOptions: AVAudioSession.CategoryOptions = [
                    .allowBluetooth,
                    .allowBluetoothA2DP,
                    .defaultToSpeaker,
                    .mixWithOthers
                ]
                let needsCategoryUpdate =
                    session.category != .playAndRecord
                    || session.mode != .default
                    || !session.categoryOptions.contains(.allowBluetooth)
                    || !session.categoryOptions.contains(.allowBluetoothA2DP)
                    || !session.categoryOptions.contains(.defaultToSpeaker)
                if needsCategoryUpdate {
                    try session.setCategory(.playAndRecord, mode: .default, options: desiredOptions)
                }
            }
            if abs(session.preferredSampleRate - targetSampleRate) > 1.0 {
                try session.setPreferredSampleRate(targetSampleRate)
            }
            if abs(session.preferredIOBufferDuration - preferredBufferSeconds) > 0.001 {
                try session.setPreferredIOBufferDuration(preferredBufferSeconds)
            }
            if activate {
                try session.setActive(true, options: [])
            }
            if profile == .duplexPlayAndRecord, let outputPreference {
                applyOutputRoutePreference(outputPreference)
            }
        } catch {
            throw MicrophoneCaptureError.audioSessionFailed(error.localizedDescription)
        }
    }

    /// Convenience wrapper ensuring duplex `.playAndRecord` + `.default` session configuration.
    static func configureSharedDuplexAudioSession(
        activate: Bool,
        outputPreference: AudioOutputRoutePreference? = nil
    ) throws {
        try configureAudioSession(
            profile: .duplexPlayAndRecord,
            activate: activate,
            outputPreference: outputPreference
        )
    }

    /// Applies the user's output route preference idempotently (checks current port first so it
    /// never triggers redundant `routeChangeNotification` loops).
    /// Pass `recheckExternalRoute: true` only on explicit user preference changes (never inside
    /// `routeChangeNotification`) so switching from forced `.speaker` back to `.autoSpeaker`
    /// restores connected AirPods/Bluetooth/headphones if available.
    static func applyOutputRoutePreference(
        _ preference: AudioOutputRoutePreference,
        recheckExternalRoute: Bool = false
    ) {
        let session = AVAudioSession.sharedInstance()
        guard session.category == .playAndRecord else { return }
        let currentPortType = session.currentRoute.outputs.first?.portType

        switch preference {
        case .autoSpeaker:
            if recheckExternalRoute && currentPortType == .builtInSpeaker {
                try? session.overrideOutputAudioPort(.none)
            }
            let resolvedPortType = session.currentRoute.outputs.first?.portType
            if resolvedPortType == .builtInReceiver || resolvedPortType == nil {
                try? session.overrideOutputAudioPort(.speaker)
            }
        case .speaker:
            if currentPortType != .builtInSpeaker {
                try? session.overrideOutputAudioPort(.speaker)
            }
        case .receiver:
            if currentPortType == .builtInSpeaker {
                try? session.overrideOutputAudioPort(.none)
            }
        }
    }

    /// Concise audio session summary for Status diagnostics and copied reports.
    static func currentSessionSummary() -> String {
        let session = AVAudioSession.sharedInstance()
        let cat: String
        switch session.category {
        case .playback: cat = "Playback(立体声)"
        case .playAndRecord: cat = "PlayAndRecord"
        default: cat = session.category.rawValue
        }
        let mode: String
        switch session.mode {
        case .default: mode = "Default"
        case .measurement: mode = "Measurement"
        default: mode = session.mode.rawValue
        }
        let sysVol = Int((session.outputVolume * 100.0).rounded())
        return "\(cat) · \(mode) · 系统音量 \(sysVol)%"
    }

    /// Returns the actual active iOS audio output route display name and SF Symbol.
    static func currentOutputRouteInfo() -> (name: String, symbolName: String) {
        let session = AVAudioSession.sharedInstance()
        guard let output = session.currentRoute.outputs.first else {
            return ("外放扬声器", "speaker.wave.3.fill")
        }
        switch output.portType {
        case .builtInSpeaker:
            return ("iPhone 外放扬声器", "speaker.wave.3.fill")
        case .builtInReceiver:
            return ("iPhone 听筒", "iphone.gen3")
        case .bluetoothA2DP, .bluetoothHFP, .bluetoothLE:
            return (output.portName, "airpodspro")
        case .headphones:
            return (output.portName, "headphones")
        case .usbAudio:
            return (output.portName, "cable.connector")
        case .airPlay:
            return (output.portName, "airplayaudio")
        default:
            return (output.portName, "speaker.wave.2.fill")
        }
    }

    /// Enumerates all available hardware microphones (built-in mic capsules, AirPods/Bluetooth, USB-C).
    /// Pass `configureSessionIfNeeded: false` when called from `routeChangeNotification` to avoid loops.
    func availableInputDevices(configureSessionIfNeeded: Bool = false) -> [AudioInputDeviceOption] {
        let session = AVAudioSession.sharedInstance()
        if configureSessionIfNeeded && session.category != .playAndRecord {
            try? Self.configureSharedDuplexAudioSession(activate: false)
        }
        guard let inputs = session.availableInputs else { return [] }

        var options: [AudioInputDeviceOption] = []
        for port in inputs {
            let symbol = Self.symbolName(for: port.portType)
            if port.portType == .builtInMic,
               let sources = port.dataSources,
               sources.count > 1 {
                for ds in sources {
                    let dsId = ds.dataSourceID.intValue
                    options.append(
                        AudioInputDeviceOption(
                            id: "\(port.uid)#\(dsId)",
                            portUID: port.uid,
                            dataSourceID: dsId,
                            name: "\(port.portName) · \(ds.dataSourceName)",
                            subtitle: Self.portTypeSubtitle(for: port.portType),
                            symbolName: symbol
                        )
                    )
                }
            } else {
                options.append(
                    AudioInputDeviceOption(
                        id: port.uid,
                        portUID: port.uid,
                        dataSourceID: nil,
                        name: port.portName,
                        subtitle: Self.portTypeSubtitle(for: port.portType),
                        symbolName: symbol
                    )
                )
            }
        }
        return options
    }

    /// Returns the currently active input device ID matching `availableInputDevices()`.
    func currentInputDeviceID() -> String? {
        let session = AVAudioSession.sharedInstance()
        guard let activePort = session.currentRoute.inputs.first else {
            if let uid = preferredPortUID {
                if let dsId = preferredDataSourceID {
                    return "\(uid)#\(dsId)"
                }
                return uid
            }
            return nil
        }
        if activePort.portType == .builtInMic,
           let selectedDS = activePort.selectedDataSource,
           (activePort.dataSources?.count ?? 0) > 1 {
            return "\(activePort.uid)#\(selectedDS.dataSourceID.intValue)"
        }
        return activePort.uid
    }

    /// Selects a specific microphone hardware port (and optional built-in capsule direction).
    func selectInputDevice(_ option: AudioInputDeviceOption) throws {
        try Self.configureSharedDuplexAudioSession(activate: false)
        let session = AVAudioSession.sharedInstance()
        guard let port = session.availableInputs?.first(where: { $0.uid == option.portUID }) else {
            return
        }
        do {
            try session.setPreferredInput(port)
            if let targetDsId = option.dataSourceID,
               let ds = port.dataSources?.first(where: { $0.dataSourceID.intValue == targetDsId }) {
                try port.setPreferredDataSource(ds)
                try? session.setInputDataSource(ds)
            }
            preferredPortUID = option.portUID
            preferredDataSourceID = option.dataSourceID
            hardwareSampleRateHz = session.sampleRate
            hardwareBufferMs = session.ioBufferDuration * 1000.0
        } catch {
            throw MicrophoneCaptureError.audioSessionFailed(error.localizedDescription)
        }
    }

    private func applyPreferredInputIfConfigured() {
        guard let portUID = preferredPortUID else { return }
        let session = AVAudioSession.sharedInstance()
        guard let port = session.availableInputs?.first(where: { $0.uid == portUID }) else {
            return
        }
        try? session.setPreferredInput(port)
        if let targetDsId = preferredDataSourceID,
           let ds = port.dataSources?.first(where: { $0.dataSourceID.intValue == targetDsId }) {
            try? port.setPreferredDataSource(ds)
            try? session.setInputDataSource(ds)
        }
    }

    private static func symbolName(for portType: AVAudioSession.Port) -> String {
        switch portType {
        case .builtInMic:
            return "iphone"
        case .bluetoothHFP, .bluetoothLE, .bluetoothA2DP:
            return "airpodspro"
        case .usbAudio:
            return "cable.connector"
        case .headsetMic:
            return "headphones"
        default:
            return "mic.fill"
        }
    }

    private static func portTypeSubtitle(for portType: AVAudioSession.Port) -> String {
        switch portType {
        case .builtInMic:
            return "内置麦克风"
        case .bluetoothHFP, .bluetoothLE, .bluetoothA2DP:
            return "蓝牙音频输入"
        case .usbAudio:
            return "USB 外置麦克风"
        case .headsetMic:
            return "有线耳机麦克风"
        default:
            return "外部输入设备"
        }
    }

    func setInputGain(_ gain: Float) {
        let clamped = max(0.0, min(gain, 2.0))
        pendingInputGain = clamped
        captureState?.inputGain = clamped
    }

    func setMuted(_ muted: Bool) {
        pendingMuted = muted
        captureState?.isMuted = muted
    }

    func diagnosticsSnapshot() -> MicrophoneCaptureDiagnostics {
        guard let state = captureState else {
            return .idle
        }
        let count = state.callbackCount
        let avgMs: Double
        if count > 1, state.lastCallbackTime > state.firstCallbackTime {
            avgMs = ((state.lastCallbackTime - state.firstCallbackTime) * 1000.0) / Double(count - 1)
        } else {
            avgMs = 0
        }
        return MicrophoneCaptureDiagnostics(
            backend: "RemoteIO (48 kHz)",
            hardwareSampleRateHz: hardwareSampleRateHz,
            hardwareBufferMs: hardwareBufferMs,
            callbackCount: count,
            lastFrameCount: state.lastFrameCount,
            avgCallbackIntervalMs: avgMs,
            renderErrors: state.renderErrors
        )
    }

    func start(
        outputPreference: AudioOutputRoutePreference = .autoSpeaker,
        onSamples: @escaping SamplesHandler
    ) throws {
        stop(deactivateSession: false)

        try Self.configureSharedDuplexAudioSession(
            activate: true,
            outputPreference: outputPreference
        )
        applyPreferredInputIfConfigured()

        let session = AVAudioSession.sharedInstance()
        hardwareSampleRateHz = session.sampleRate
        hardwareBufferMs = session.ioBufferDuration * 1000.0

        var desc = AudioComponentDescription(
            componentType: kAudioUnitType_Output,
            componentSubType: kAudioUnitSubType_RemoteIO,
            componentManufacturer: kAudioUnitManufacturer_Apple,
            componentFlags: 0,
            componentFlagsMask: 0
        )
        guard let component = AudioComponentFindNext(nil, &desc) else {
            throw MicrophoneCaptureError.componentNotFound
        }

        var unit: AudioComponentInstance?
        let newStatus = AudioComponentInstanceNew(component, &unit)
        guard newStatus == noErr, let au = unit else {
            throw MicrophoneCaptureError.audioUnitFailed(stage: "InstanceNew", status: newStatus)
        }

        do {
            var enableInput: UInt32 = 1
            try checkStatus(
                AudioUnitSetProperty(
                    au,
                    kAudioOutputUnitProperty_EnableIO,
                    kAudioUnitScope_Input,
                    1,
                    &enableInput,
                    UInt32(MemoryLayout<UInt32>.size)
                ),
                stage: "EnableInput"
            )

            var disableOutput: UInt32 = 0
            try checkStatus(
                AudioUnitSetProperty(
                    au,
                    kAudioOutputUnitProperty_EnableIO,
                    kAudioUnitScope_Output,
                    0,
                    &disableOutput,
                    UInt32(MemoryLayout<UInt32>.size)
                ),
                stage: "DisableOutput"
            )

            var asbd = AudioStreamBasicDescription(
                mSampleRate: Self.targetSampleRate,
                mFormatID: kAudioFormatLinearPCM,
                mFormatFlags: kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked,
                mBytesPerPacket: 4,
                mFramesPerPacket: 1,
                mBytesPerFrame: 4,
                mChannelsPerFrame: 1,
                mBitsPerChannel: 32,
                mReserved: 0
            )
            try checkStatus(
                AudioUnitSetProperty(
                    au,
                    kAudioUnitProperty_StreamFormat,
                    kAudioUnitScope_Output,
                    1,
                    &asbd,
                    UInt32(MemoryLayout<AudioStreamBasicDescription>.size)
                ),
                stage: "StreamFormat"
            )

            var maxFrames = UInt32(Self.maxFramesPerSlice)
            try checkStatus(
                AudioUnitSetProperty(
                    au,
                    kAudioUnitProperty_MaximumFramesPerSlice,
                    kAudioUnitScope_Global,
                    0,
                    &maxFrames,
                    UInt32(MemoryLayout<UInt32>.size)
                ),
                stage: "MaxFramesPerSlice"
            )

            var shouldAllocate: UInt32 = 0
            try checkStatus(
                AudioUnitSetProperty(
                    au,
                    kAudioUnitProperty_ShouldAllocateBuffer,
                    kAudioUnitScope_Output,
                    1,
                    &shouldAllocate,
                    UInt32(MemoryLayout<UInt32>.size)
                ),
                stage: "ShouldAllocateBuffer"
            )

            let state = RemoteIOCaptureState(maxFrames: Self.maxFramesPerSlice, onSamples: onSamples)
            state.audioUnit = au
            state.inputGain = pendingInputGain
            state.isMuted = pendingMuted

            var callbackStruct = AURenderCallbackStruct(
                inputProc: remoteIOInputCallback,
                inputProcRefCon: Unmanaged.passUnretained(state).toOpaque()
            )
            try checkStatus(
                AudioUnitSetProperty(
                    au,
                    kAudioOutputUnitProperty_SetInputCallback,
                    kAudioUnitScope_Global,
                    0,
                    &callbackStruct,
                    UInt32(MemoryLayout<AURenderCallbackStruct>.size)
                ),
                stage: "SetInputCallback"
            )

            try checkStatus(AudioUnitInitialize(au), stage: "Initialize")
            try checkStatus(AudioOutputUnitStart(au), stage: "Start")

            self.audioUnit = au
            self.captureState = state
            installAudioSessionObservers()
        } catch {
            AudioOutputUnitStop(au)
            AudioUnitUninitialize(au)
            AudioComponentInstanceDispose(au)
            throw error
        }
    }

    func stop(deactivateSession: Bool = true) {
        removeAudioSessionObservers()
        if let au = audioUnit {
            // Stop and dispose BEFORE releasing `captureState` so no callback can dereference it.
            AudioOutputUnitStop(au)
            AudioUnitUninitialize(au)
            AudioComponentInstanceDispose(au)
            audioUnit = nil
        }
        captureState = nil
        hardwareSampleRateHz = 0
        hardwareBufferMs = 0
        if deactivateSession {
            try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
        }
    }

    private func checkStatus(_ status: OSStatus, stage: String) throws {
        guard status == noErr else {
            throw MicrophoneCaptureError.audioUnitFailed(stage: stage, status: status)
        }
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
                self.stop(deactivateSession: false)
                self.onInterrupted?("系统中断了麦克风采集（例如来电或录音占用），已停止麦克风串流")
            }
        }

        routeChangeObserver = center.addObserver(
            forName: AVAudioSession.routeChangeNotification,
            object: AVAudioSession.sharedInstance(),
            queue: .main
        ) { [weak self] notification in
            guard let self else { return }
            self.onInputsChanged?()
            guard let userInfo = notification.userInfo,
                  let rawReason = userInfo[AVAudioSessionRouteChangeReasonKey] as? UInt,
                  let reason = AVAudioSession.RouteChangeReason(rawValue: rawReason) else {
                return
            }
            if reason == .oldDeviceUnavailable {
                self.stop(deactivateSession: false)
                self.onInterrupted?("外接音频输入设备已断开，已停止麦克风串流")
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

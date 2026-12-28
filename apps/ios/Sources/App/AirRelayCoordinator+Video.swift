import AVFoundation
import Foundation
import SwiftUI
import UIKit

enum CameraRunMode {
    case off
    case preview
    case streaming
}

// Video capture, encoding, and sender lifecycle owned by the application coordinator.
extension AirRelayCoordinator {
    // MARK: - Video Capture & Broadcast Orchestration
    static var cameraPreviewResolution: VideoResolutionPreset { .p720 }
    static var cameraPreviewFps: VideoFpsPreset { .fps30 }

    func setVideoTabVisible(_ visible: Bool) {
        isVideoTabVisible = visible
        if visible && videoSourceMode == .camera {
            startCameraPreviewIfPermitted()
        } else {
            reconcileCameraCapture()
        }
    }

    func updateVideoEnabled(_ enabled: Bool) {
        triggerSwitchHaptic()
        videoEnabled = enabled
        UserDefaults.standard.set(enabled, forKey: DefaultsKey.videoEnabled)

        guard isSessionActive && !isPausedByInterruption else {
            if !enabled {
                stopVideoChannelOnly()
            }
            appendLog(enabled ? "视频采集推流已启用（开始串流后生效）" : "视频采集推流已关闭")
            return
        }

        if enabled {
            if let targetId = primaryOnlineSendTargetId {
                startVideoChannel(to: targetId)
            } else {
                appendLog("视频采集已就绪，将在目标设备上线后自动启动")
            }
        } else {
            stopVideoChannelOnly()
            appendLog("已关闭视频采集推流（串流保持开启，随时可重新启用）")
        }
    }

    func updateVideoSourceMode(_ mode: VideoSourceMode) {
        guard mode != videoSourceMode else { return }
        triggerSegmentedHaptic()
        videoSourceMode = mode
        UserDefaults.standard.set(mode.rawValue, forKey: DefaultsKey.videoSourceMode)

        if isVideoStreaming, let targetId = selectedTargetDevice?.deviceId {
            stopVideoChannelOnly()
            startVideoChannel(to: targetId)
        } else if isVideoTabVisible {
            if mode == .camera {
                startCameraPreviewIfPermitted()
            } else {
                reconcileCameraCapture()
            }
        }
        appendLog("视频采集源已切换为：\(mode.title)")
    }

    func updateVideoResolution(_ resolution: VideoResolutionPreset) {
        guard resolution != videoResolution else { return }
        triggerSegmentedHaptic()
        videoResolution = resolution
        UserDefaults.standard.set(resolution.rawValue, forKey: DefaultsKey.videoResolution)
        applyCameraAndEncoderConfig()
    }

    func updateVideoFps(_ fps: VideoFpsPreset) {
        guard fps != videoFps else { return }
        triggerSegmentedHaptic()
        videoFps = fps
        UserDefaults.standard.set(fps.rawValue, forKey: DefaultsKey.videoFps)
        applyCameraAndEncoderConfig()
    }

    func updateVideoBitrate(_ bitrate: VideoBitratePreset) {
        guard bitrate != videoBitrate else { return }
        triggerSegmentedHaptic()
        videoBitrate = bitrate
        UserDefaults.standard.set(bitrate.rawValue, forKey: DefaultsKey.videoBitrate)
        applyCameraAndEncoderConfig()
    }

    func selectCameraLens(_ lens: CameraLensOption) {
        triggerHaptic(.light)
        selectedCameraLensId = lens.id
        UserDefaults.standard.set(lens.id, forKey: DefaultsKey.selectedCameraLens)
        if !lens.supportsTorch {
            torchEnabled = false
        }
        applyCameraAndEncoderConfig()
        appendLog("摄像头镜头切换为：\(lens.name)")
    }

    func flipCamera() {
        let wantFront = !(selectedCameraLens?.isFront ?? false)
        if let target = availableCameraLenses.first(where: { $0.isFront == wantFront }) {
            selectCameraLens(target)
        }
    }

    func updateCameraMirrored(_ mirrored: Bool) {
        triggerSwitchHaptic()
        cameraMirrored = mirrored
        UserDefaults.standard.set(mirrored, forKey: DefaultsKey.cameraMirrored)
        applyCameraAndEncoderConfig()
    }

    func toggleTorch() {
        guard selectedCameraLens?.supportsTorch == true else { return }
        triggerSwitchHaptic()
        torchEnabled.toggle()
        applyCameraAndEncoderConfig()
    }

    func updateBroadcastSystemAudioEnabled(_ enabled: Bool) {
        triggerSwitchHaptic()
        broadcastSystemAudioEnabled = enabled
        UserDefaults.standard.set(enabled, forKey: DefaultsKey.broadcastSystemAudio)
        syncBroadcastAudioForwardingFlag()
        syncOutboundAudioTransportIfNeeded(targetId: selectedTargetDevice?.deviceId)
        appendLog(enabled ? "录屏同时采集系统声音已开启" : "录屏同时采集系统声音已关闭")
    }

    func requestVideoKeyframe() {
        triggerHaptic(.light)
        forceVideoKeyframe()
    }

    var isVideoTargetSubscribed: Bool {
        guard let target = videoTargetDeviceId else { return false }
        return snapshot?.remoteVideoControl?.receiverStates?[target]?.subscribed ?? true
    }

    func forceVideoKeyframe() {
        guard isVideoStreaming, isVideoTargetSubscribed else { return }
        if videoSourceMode == .camera {
            videoEncoder.forceKeyFrame()
        } else {
            broadcastBridge.requestVideoKeyframe()
        }
    }

    func reconcileCameraCapture() {
        let nextMode: CameraRunMode
        if isInBackground || videoSourceMode != .camera || cameraPermission != .granted {
            nextMode = .off
        } else if isVideoStreaming && isVideoTargetSubscribed {
            nextMode = .streaming
        } else {
            nextMode = isVideoTabVisible ? .preview : .off
        }
        guard cameraRunMode != nextMode else { return }
        cameraRunMode = nextMode
        if nextMode != .streaming {
            videoEncoder.stop()
        }
        if nextMode == .off {
            cameraCapture.stopPreview()
        } else {
            applyCameraAndEncoderConfig()
        }
    }

    func applyCameraAndEncoderConfig() {
        guard cameraRunMode != .off else { return }
        let streaming = cameraRunMode == .streaming
        if streaming {
            let dims = videoResolution.dimensions
            videoEncoder.configure(
                width: dims.width,
                height: dims.height,
                fps: videoFps.rawValue,
                bitrateBps: videoBitrate.rawValue,
                isScreenBroadcast: false
            )
        }
        cameraCapture.startPreview(
            lensId: selectedCameraLensId,
            resolution: streaming ? videoResolution : Self.cameraPreviewResolution,
            fps: streaming ? videoFps : Self.cameraPreviewFps,
            mirrored: cameraMirrored,
            torchEnabled: torchEnabled
        )
        cameraCapture.setStreamingFrames(streaming)
    }

    private func startCameraPreviewIfPermitted() {
        Task {
            let granted = await ensureCameraPermission()
            guard granted else { return }
            reconcileCameraCapture()
        }
    }

    func triggerSystemBroadcastSheet() {
        Task { @MainActor in
            try? await Task.sleep(nanoseconds: 120_000_000)
            self.broadcastTriggerController.triggerBroadcastSheet()
        }
    }

    func startVideoChannel(to deviceId: String) {
        guard let target = snapshot?.pairedDevices.first(where: { $0.deviceId == deviceId }),
              let (host, servicePort) = Self.parseHostAndPort(target.address) else {
            bannerError = "无法解析目标设备的局域网地址"
            return
        }
        let localId = snapshot?.localDeviceId ?? "ios-unknown"
        videoTargetDeviceId = deviceId
        videoStartGeneration &+= 1
        let generation = videoStartGeneration

        switch videoSourceMode {
        case .camera:
            if !needsReplayKitBroadcast {
                broadcastBridge.stop(stopRemoteBroadcast: true)
            }
            Task {
                let granted = await ensureCameraPermission()
                guard generation == videoStartGeneration,
                      isSessionActive && !isPausedByInterruption && videoEnabled && videoSourceMode == .camera else {
                    return
                }
                guard granted else {
                    bannerError = "未获得相机权限，请在“设置 → 隐私与安全性 → 相机”中允许 AirRelay"
                    appendLog("相机权限未授权，无法开始摄像头串流", isWarning: true)
                    return
                }
                videoSender.start(
                    targetHost: host,
                    servicePort: servicePort,
                    localDeviceId: localId,
                    sourceLabel: "摄像头 · \(selectedCameraLens?.shortName ?? "主摄")"
                )
                isVideoStreaming = true
                reconcileCameraCapture()
                forceVideoKeyframe()
                syncOutboundAudioTransportIfNeeded(targetId: deviceId)
                let vPort = VideoUdpSender.videoPort(forServicePort: servicePort)
                appendLog("摄像头 H.264 串流已启动 → \(host):\(vPort) (\(videoResolution.label) \(videoFps.label))")
            }

        case .screenBroadcast:
            reconcileCameraCapture()
            videoSender.start(
                targetHost: host,
                servicePort: servicePort,
                localDeviceId: localId,
                sourceLabel: "屏幕录制 (ReplayKit)"
            )
            broadcastBridge.start()
            isVideoStreaming = true
            syncOutboundAudioTransportIfNeeded(targetId: deviceId)
            syncBroadcastAudioForwardingFlag()
            forceVideoKeyframe()
            if !isBroadcastReceiving {
                triggerSystemBroadcastSheet()
            }
            let vPort = VideoUdpSender.videoPort(forServicePort: servicePort)
            appendLog("已弹出系统录屏权限并启动录屏中继 → \(host):\(vPort)")
        }
    }

    func stopVideoChannelOnly() {
        let keepBroadcastForSystemAudio = isSessionActive
            && !isPausedByInterruption
            && micEnabled
            && audioCaptureMode.usesSystemAudio
        let shouldStopBroadcast = !keepBroadcastForSystemAudio && (isVideoStreaming || isBroadcastReceiving)
        videoStartGeneration &+= 1
        videoTargetDeviceId = nil
        isVideoStreaming = false
        reconcileCameraCapture()
        videoSender.stop()
        if shouldStopBroadcast {
            broadcastBridge.setCaptureModes(
                forwardVideo: false,
                forwardSystemAudio: false
            )
            broadcastBridge.stop(stopRemoteBroadcast: true)
            isBroadcastReceiving = false
        } else {
            syncBroadcastAudioForwardingFlag()
        }
        syncOutboundAudioTransportIfNeeded(targetId: selectedTargetDevice?.deviceId)
        if let bridge, !needsAudioOutputUnitRunning && audioPlayback.isRunning {
            syncPlaybackEngineAsync(wantEnabled: false, bridge: bridge)
        }
        videoTelemetry = .idle
    }

    private static func parseHostAndPort(_ address: String) -> (String, UInt16)? {
        let trimmed = address.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let lastColon = trimmed.lastIndex(of: ":") else {
            return trimmed.isEmpty ? nil : (trimmed, 8899)
        }
        let host = String(trimmed[..<lastColon]).trimmingCharacters(in: CharacterSet(charactersIn: "[]"))
        let portStr = String(trimmed[trimmed.index(after: lastColon)...])
        guard !host.isEmpty, let port = UInt16(portStr) else { return nil }
        return (host, port)
    }

    func refreshCameraPermissionState() {
        switch AVCaptureDevice.authorizationStatus(for: .video) {
        case .authorized:
            cameraPermission = .granted
        case .denied, .restricted:
            cameraPermission = .denied
        case .notDetermined:
            cameraPermission = .undetermined
        @unknown default:
            cameraPermission = .undetermined
        }
    }

    private func ensureCameraPermission() async -> Bool {
        refreshCameraPermissionState()
        switch cameraPermission {
        case .granted:
            return true
        case .denied:
            return false
        case .undetermined:
            let granted = await AVCaptureDevice.requestAccess(for: .video)
            refreshCameraPermissionState()
            if granted {
                availableCameraLenses = CameraCaptureService.discoverAvailableLenses()
                if selectedCameraLensId == nil {
                    selectedCameraLensId = availableCameraLenses.first?.id
                }
            }
            return granted
        }
    }

}

import AVFoundation
import CoreMedia
import CoreVideo
import Foundation
import SwiftUI
import UIKit

/// Hardware camera lens descriptor discovered via `AVCaptureDevice.DiscoverySession`.
struct CameraLensOption: Identifiable, Equatable {
    let id: String
    let name: String
    let shortName: String
    let isFront: Bool
    let supportsTorch: Bool
}

/// Low-latency iOS camera capture adapter built on `AVFoundation`.
///
/// Decoupling rule:
/// - Lives strictly in `Platform`; never depends on SwiftUI state or Rust FFI.
/// - Session configuration runs on `sessionQueue`, video frame delivery on `captureQueue`.
final class CameraCaptureService: NSObject, AVCaptureVideoDataOutputSampleBufferDelegate {
    let captureSession = AVCaptureSession()

    private let sessionQueue = DispatchQueue(
        label: "com.airrelay.ios.camera-session",
        qos: .userInitiated
    )
    private let captureQueue = DispatchQueue(
        label: "com.airrelay.ios.camera-capture",
        qos: .userInteractive
    )

    private var currentInput: AVCaptureDeviceInput?
    private let videoOutput = AVCaptureVideoDataOutput()
    private var activeDevice: AVCaptureDevice?
    private var selectedDeviceId: String?
    private var desiredResolution: VideoResolutionPreset = .p1080
    private var desiredFps: VideoFpsPreset = .fps30
    private var mirrored: Bool = true
    private var torchEnabled: Bool = false
    private var isConfigured = false
    private var shouldEmitFrames = false

    var onPixelBuffer: ((CVPixelBuffer, CMTime) -> Void)?

    static func discoverAvailableLenses() -> [CameraLensOption] {
        let deviceTypes: [AVCaptureDevice.DeviceType] = [
            .builtInWideAngleCamera,
            .builtInUltraWideCamera,
            .builtInTelephotoCamera,
            .builtInTrueDepthCamera
        ]
        let backDiscovery = AVCaptureDevice.DiscoverySession(
            deviceTypes: deviceTypes,
            mediaType: .video,
            position: .back
        )
        let frontDiscovery = AVCaptureDevice.DiscoverySession(
            deviceTypes: [.builtInWideAngleCamera, .builtInTrueDepthCamera],
            mediaType: .video,
            position: .front
        )

        var seen = Set<String>()
        var options: [CameraLensOption] = []

        for device in backDiscovery.devices {
            guard seen.insert(device.uniqueID).inserted else { continue }
            let (name, shortName) = Self.lensLabels(for: device)
            options.append(
                CameraLensOption(
                    id: device.uniqueID,
                    name: name,
                    shortName: shortName,
                    isFront: false,
                    supportsTorch: device.hasTorch
                )
            )
        }
        if let front = frontDiscovery.devices.first, seen.insert(front.uniqueID).inserted {
            options.append(
                CameraLensOption(
                    id: front.uniqueID,
                    name: "前置摄像头",
                    shortName: "前置",
                    isFront: true,
                    supportsTorch: false
                )
            )
        }
        return options
    }

    private static func lensLabels(for device: AVCaptureDevice) -> (String, String) {
        switch device.deviceType {
        case .builtInUltraWideCamera:
            return ("后置超广角 (0.5×)", "超广角")
        case .builtInTelephotoCamera:
            return ("后置长焦", "长焦")
        default:
            return ("后置广角主摄 (1×)", "主摄")
        }
    }

    func startPreview(
        lensId: String?,
        resolution: VideoResolutionPreset,
        fps: VideoFpsPreset,
        mirrored: Bool,
        torchEnabled: Bool
    ) {
        sessionQueue.async { [weak self] in
            guard let self else { return }
            self.selectedDeviceId = lensId
            self.desiredResolution = resolution
            self.desiredFps = fps
            self.mirrored = mirrored
            self.torchEnabled = torchEnabled
            self.configureSessionLocked()
            if !self.captureSession.isRunning {
                self.captureSession.startRunning()
            }
            self.applyTorchLocked()
        }
    }

    func stopPreview() {
        sessionQueue.async { [weak self] in
            guard let self else { return }
            self.shouldEmitFrames = false
            self.torchEnabled = false
            self.applyTorchLocked()
            if self.captureSession.isRunning {
                self.captureSession.stopRunning()
            }
        }
    }

    func setStreamingFrames(_ enabled: Bool) {
        captureQueue.async { [weak self] in
            self?.shouldEmitFrames = enabled
        }
    }

    func updateConfiguration(
        lensId: String?,
        resolution: VideoResolutionPreset,
        fps: VideoFpsPreset,
        mirrored: Bool,
        torchEnabled: Bool
    ) {
        sessionQueue.async { [weak self] in
            guard let self else { return }
            let needsReconfigure =
                self.selectedDeviceId != lensId
                || self.desiredResolution != resolution
                || self.desiredFps != fps
                || self.mirrored != mirrored
            self.selectedDeviceId = lensId
            self.desiredResolution = resolution
            self.desiredFps = fps
            self.mirrored = mirrored
            self.torchEnabled = torchEnabled
            if needsReconfigure || !self.isConfigured {
                self.configureSessionLocked()
            }
            self.applyTorchLocked()
        }
    }

    private func configureSessionLocked() {
        let targetDevice: AVCaptureDevice?
        if let selectedDeviceId, let matched = AVCaptureDevice(uniqueID: selectedDeviceId) {
            targetDevice = matched
        } else {
            targetDevice = AVCaptureDevice.default(.builtInWideAngleCamera, for: .video, position: .back)
                ?? AVCaptureDevice.default(for: .video)
        }
        guard let device = targetDevice else { return }

        captureSession.beginConfiguration()
        defer { captureSession.commitConfiguration() }

        let preset: AVCaptureSession.Preset = desiredResolution == .p1080 ? .hd1920x1080 : .hd1280x720
        if captureSession.canSetSessionPreset(preset) {
            captureSession.sessionPreset = preset
        }

        if currentInput?.device.uniqueID != device.uniqueID {
            if let existing = currentInput {
                captureSession.removeInput(existing)
                currentInput = nil
            }
            if let newInput = try? AVCaptureDeviceInput(device: device),
               captureSession.canAddInput(newInput) {
                captureSession.addInput(newInput)
                currentInput = newInput
            }
        }
        activeDevice = device

        if !isConfigured {
            videoOutput.videoSettings = [
                kCVPixelBufferPixelFormatTypeKey as String: Int(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange)
            ]
            videoOutput.alwaysDiscardsLateVideoFrames = true
            videoOutput.setSampleBufferDelegate(self, queue: captureQueue)
            if captureSession.canAddOutput(videoOutput) {
                captureSession.addOutput(videoOutput)
            }
            isConfigured = true
        }

        if let connection = videoOutput.connection(with: .video) {
            if #available(iOS 17.0, *) {
                if connection.isVideoRotationAngleSupported(90) {
                    connection.videoRotationAngle = 90
                }
            } else if connection.isVideoOrientationSupported {
                connection.videoOrientation = .portrait
            }
            if connection.isVideoMirroringSupported {
                connection.automaticallyAdjustsVideoMirroring = false
                connection.isVideoMirrored = (device.position == .front) && mirrored
            }
        }

        applyFrameRateLocked(on: device)
    }

    private func applyFrameRateLocked(on device: AVCaptureDevice) {
        let targetFps = Double(desiredFps.rawValue)
        let supportedRanges = device.activeFormat.videoSupportedFrameRateRanges
        let maxSupported = supportedRanges.map(\.maxFrameRate).max() ?? 30.0
        let clampedFps = min(targetFps, maxSupported)
        guard clampedFps >= 15.0 else { return }

        let frameDuration = CMTime(value: 1, timescale: CMTimeScale(clampedFps.rounded()))
        do {
            try device.lockForConfiguration()
            device.activeVideoMinFrameDuration = frameDuration
            device.activeVideoMaxFrameDuration = frameDuration
            device.unlockForConfiguration()
        } catch {
            // Keep default device frame rate if locked by system.
        }
    }

    private func applyTorchLocked() {
        guard let device = activeDevice, device.hasTorch, device.position == .back else { return }
        do {
            try device.lockForConfiguration()
            if torchEnabled && captureSession.isRunning {
                try device.setTorchModeOn(level: 0.7)
            } else if device.torchMode != .off {
                device.torchMode = .off
            }
            device.unlockForConfiguration()
        } catch {
            // Ignore torch errors when thermal-throttled.
        }
    }

    func captureOutput(
        _ output: AVCaptureOutput,
        didOutput sampleBuffer: CMSampleBuffer,
        from connection: AVCaptureConnection
    ) {
        guard shouldEmitFrames,
              let pixelBuffer = CMSampleBufferGetImageBuffer(sampleBuffer) else {
            return
        }
        let pts = CMSampleBufferGetPresentationTimeStamp(sampleBuffer)
        onPixelBuffer?(pixelBuffer, pts)
    }
}

/// Native UIKit host view whose backing layer is `AVCaptureVideoPreviewLayer`.
final class CameraPreviewUIView: UIView {
    override class var layerClass: AnyClass {
        AVCaptureVideoPreviewLayer.self
    }

    var previewLayer: AVCaptureVideoPreviewLayer {
        layer as! AVCaptureVideoPreviewLayer
    }
}

/// Zero-copy native SwiftUI live camera preview backed by `AVCaptureVideoPreviewLayer`.
struct CameraPreviewView: UIViewRepresentable {
    let session: AVCaptureSession

    func makeUIView(context: Context) -> CameraPreviewUIView {
        let view = CameraPreviewUIView()
        view.backgroundColor = .black
        view.previewLayer.session = session
        view.previewLayer.videoGravity = .resizeAspectFill
        return view
    }

    func updateUIView(_ uiView: CameraPreviewUIView, context: Context) {
        if uiView.previewLayer.session !== session {
            uiView.previewLayer.session = session
        }
    }
}

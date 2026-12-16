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

/// Low-latency iOS/iPadOS camera capture adapter built on `AVFoundation`.
///
/// Properly handles iPhone & iPad portrait/landscape rotations for both front and back cameras
/// using `AVCaptureDevice.RotationCoordinator` (iOS 17+) with interface-orientation fallback on iOS 16.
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
    private weak var attachedPreviewLayer: AVCaptureVideoPreviewLayer?
    private var rotationCoordinatorObject: AnyObject?
    private var previewAngleObservation: NSKeyValueObservation?
    private var captureAngleObservation: NSKeyValueObservation?
    private var orientationObserver: NSObjectProtocol?

    private var selectedDeviceId: String?
    private var desiredResolution: VideoResolutionPreset = .p1080
    private var desiredFps: VideoFpsPreset = .fps30
    private var mirrored: Bool = true
    private var torchEnabled: Bool = false
    private var zoomFactor: CGFloat = 1.0
    private var stabilizationEnabled: Bool = true
    private var isConfigured = false
    private var shouldEmitFrames = false

    var onPixelBuffer: ((CVPixelBuffer, CMTime) -> Void)?
    var onFrameRateUnavailable: ((String, Int) -> Void)?

    override init() {
        super.init()
        orientationObserver = NotificationCenter.default.addObserver(
            forName: UIDevice.orientationDidChangeNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            self?.syncOrientationFromMainThread()
        }
    }

    deinit {
        if let orientationObserver {
            NotificationCenter.default.removeObserver(orientationObserver)
        }
        previewAngleObservation?.invalidate()
        captureAngleObservation?.invalidate()
    }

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

    /// Registers the active `AVCaptureVideoPreviewLayer` so `RotationCoordinator` keeps both
    /// on-screen preview and encoded H.264 output aligned across iPhone & iPad rotations.
    @MainActor
    func attachPreviewLayer(_ layer: AVCaptureVideoPreviewLayer) {
        let changed = attachedPreviewLayer !== layer
        attachedPreviewLayer = layer
        if changed {
            sessionQueue.async { [weak self] in
                guard let self, let device = self.activeDevice else { return }
                self.installRotationCoordinatorLocked(for: device)
            }
        } else {
            syncOrientationFromMainThread()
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

    /// Applies hardware ISP optical/digital zoom directly on `AVCaptureDevice` (zero PC CPU cost).
    func setZoomFactor(_ factor: CGFloat) {
        sessionQueue.async { [weak self] in
            guard let self else { return }
            self.zoomFactor = max(1.0, min(factor, 5.0))
            self.applyZoomLocked()
        }
    }

    /// Toggles hardware video stabilization on the camera capture connection.
    func setStabilizationEnabled(_ enabled: Bool) {
        sessionQueue.async { [weak self] in
            guard let self else { return }
            self.stabilizationEnabled = enabled
            if let connection = self.videoOutput.connection(with: .video),
               connection.isVideoStabilizationSupported {
                connection.preferredVideoStabilizationMode = enabled ? .standard : .off
            }
        }
    }

    private func applyZoomLocked() {
        guard let device = activeDevice else { return }
        let minZ = max(1.0, device.minAvailableVideoZoomFactor)
        let maxZ = min(5.0, device.activeFormat.videoMaxZoomFactor)
        let clamped = max(minZ, min(zoomFactor, maxZ))
        if (try? device.lockForConfiguration()) != nil {
            device.videoZoomFactor = clamped
            device.unlockForConfiguration()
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
            if connection.isVideoMirroringSupported {
                connection.automaticallyAdjustsVideoMirroring = false
                connection.isVideoMirrored = (device.position == .front) && mirrored
            }
            if connection.isVideoStabilizationSupported {
                connection.preferredVideoStabilizationMode = stabilizationEnabled ? .standard : .off
            }
        }

        applyFrameRateLocked(on: device)
        applyZoomLocked()
        installRotationCoordinatorLocked(for: device)
    }

    private func installRotationCoordinatorLocked(for device: AVCaptureDevice) {
        if #available(iOS 17.0, *) {
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                let previewLayer = self.attachedPreviewLayer
                let coordinator = AVCaptureDevice.RotationCoordinator(
                    device: device,
                    previewLayer: previewLayer
                )
                self.previewAngleObservation?.invalidate()
                self.captureAngleObservation?.invalidate()
                self.rotationCoordinatorObject = coordinator

                self.applyRotationAngles(
                    previewAngle: coordinator.videoRotationAngleForHorizonLevelPreview,
                    captureAngle: coordinator.videoRotationAngleForHorizonLevelCapture
                )

                self.previewAngleObservation = coordinator.observe(
                    \.videoRotationAngleForHorizonLevelPreview,
                    options: [.new]
                ) { [weak self] coord, _ in
                    let previewAngle = coord.videoRotationAngleForHorizonLevelPreview
                    let captureAngle = coord.videoRotationAngleForHorizonLevelCapture
                    DispatchQueue.main.async {
                        self?.applyRotationAngles(previewAngle: previewAngle, captureAngle: captureAngle)
                    }
                }

                self.captureAngleObservation = coordinator.observe(
                    \.videoRotationAngleForHorizonLevelCapture,
                    options: [.new]
                ) { [weak self] coord, _ in
                    let previewAngle = coord.videoRotationAngleForHorizonLevelPreview
                    let captureAngle = coord.videoRotationAngleForHorizonLevelCapture
                    DispatchQueue.main.async {
                        self?.applyRotationAngles(previewAngle: previewAngle, captureAngle: captureAngle)
                    }
                }
            }
        } else {
            DispatchQueue.main.async { [weak self] in
                self?.syncOrientationFromMainThread()
            }
        }
    }

    @available(iOS 17.0, *)
    private func applyRotationAngles(previewAngle: CGFloat, captureAngle: CGFloat) {
        if let previewConn = attachedPreviewLayer?.connection,
           previewConn.isVideoRotationAngleSupported(previewAngle) {
            previewConn.videoRotationAngle = previewAngle
        }
        sessionQueue.async { [weak self] in
            guard let self else { return }
            if let captureConn = self.videoOutput.connection(with: .video),
               captureConn.isVideoRotationAngleSupported(captureAngle) {
                captureConn.videoRotationAngle = captureAngle
            }
        }
    }

    private func syncOrientationFromMainThread() {
        if #available(iOS 17.0, *) {
            if let coord = rotationCoordinatorObject as? AVCaptureDevice.RotationCoordinator {
                applyRotationAngles(
                    previewAngle: coord.videoRotationAngleForHorizonLevelPreview,
                    captureAngle: coord.videoRotationAngleForHorizonLevelCapture
                )
                return
            }
        }

        let interfaceOrientation = Self.currentInterfaceOrientation()
        let videoOrientation = Self.videoOrientation(from: interfaceOrientation)
        if let previewConn = attachedPreviewLayer?.connection,
           previewConn.isVideoOrientationSupported {
            previewConn.videoOrientation = videoOrientation
        }
        sessionQueue.async { [weak self] in
            guard let self else { return }
            if let captureConn = self.videoOutput.connection(with: .video),
               captureConn.isVideoOrientationSupported {
                captureConn.videoOrientation = videoOrientation
            }
        }
    }

    private static func currentInterfaceOrientation() -> UIInterfaceOrientation {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        return scenes.first(where: { $0.activationState == .foregroundActive })?.interfaceOrientation
            ?? scenes.first?.interfaceOrientation
            ?? .portrait
    }

    private static func videoOrientation(from orientation: UIInterfaceOrientation) -> AVCaptureVideoOrientation {
        switch orientation {
        case .landscapeLeft: return .landscapeLeft
        case .landscapeRight: return .landscapeRight
        case .portraitUpsideDown: return .portraitUpsideDown
        default: return .portrait
        }
    }

    private func applyFrameRateLocked(on device: AVCaptureDevice) {
        let targetFps = Double(desiredFps.rawValue)
        let dimensions = desiredResolution.dimensions
        let matchingFormat = device.formats.first { format in
            let size = CMVideoFormatDescriptionGetDimensions(format.formatDescription)
            return min(Int(size.width), Int(size.height)) == min(dimensions.width, dimensions.height)
                && max(Int(size.width), Int(size.height)) == max(dimensions.width, dimensions.height)
                && format.videoSupportedFrameRateRanges.contains { range in
                    range.minFrameRate <= targetFps && range.maxFrameRate >= targetFps
                }
        }

        do {
            try device.lockForConfiguration()
            if let matchingFormat {
                // A session preset may select a 30 fps format even when the camera can do 720p60.
                // Setting activeFormat switches the session to inputPriority while configuring.
                device.activeFormat = matchingFormat
            }
            let supportedRange = device.activeFormat.videoSupportedFrameRateRanges.first {
                $0.minFrameRate <= targetFps && $0.maxFrameRate >= targetFps
            }
            guard supportedRange != nil else {
                device.unlockForConfiguration()
                onFrameRateUnavailable?(device.localizedName, desiredFps.rawValue)
                return
            }
            let frameDuration = CMTime(value: 1, timescale: CMTimeScale(desiredFps.rawValue))
            device.activeVideoMinFrameDuration = frameDuration
            device.activeVideoMaxFrameDuration = frameDuration
            device.unlockForConfiguration()
        } catch {
            // Keep the device's supported default if exclusive configuration is unavailable.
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
    let cameraService: CameraCaptureService

    func makeUIView(context: Context) -> CameraPreviewUIView {
        let view = CameraPreviewUIView()
        view.backgroundColor = .black
        view.previewLayer.session = cameraService.captureSession
        view.previewLayer.videoGravity = .resizeAspectFill
        cameraService.attachPreviewLayer(view.previewLayer)
        return view
    }

    func updateUIView(_ uiView: CameraPreviewUIView, context: Context) {
        if uiView.previewLayer.session !== cameraService.captureSession {
            uiView.previewLayer.session = cameraService.captureSession
        }
        cameraService.attachPreviewLayer(uiView.previewLayer)
    }
}

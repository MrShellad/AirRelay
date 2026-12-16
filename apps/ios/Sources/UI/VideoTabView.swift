import SwiftUI

/// Tab 2: Video ("视频") — adaptive iPhone/iPad landscape layout with live camera preview,
/// multi-lens/resolution/fps/bitrate/torch controls, ReplayKit screen broadcast, and system-audio-only mode.
struct VideoTabView: View {
    @ObservedObject var coordinator: AirRelayCoordinator
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass

    var body: some View {
        VStack(spacing: 16) {
            sourceModePickerCard

            if coordinator.videoSourceMode == .camera {
                if horizontalSizeClass == .regular {
                    HStack(alignment: .top, spacing: 18) {
                        cameraPreviewCard(previewHeight: 420)
                            .frame(maxWidth: .infinity)
                        VStack(spacing: 16) {
                            cameraSettingsCard
                            videoMasterToggleCard
                        }
                        .frame(width: 360)
                    }
                } else {
                    cameraPreviewCard(previewHeight: 300)
                    cameraSettingsCard
                    videoMasterToggleCard
                }
            } else {
                replayKitBroadcastCard
                videoMasterToggleCard
            }
        }
        .onAppear {
            coordinator.setVideoTabVisible(true)
        }
        .onDisappear {
            coordinator.setVideoTabVisible(false)
        }
    }

    private var sourceModePickerCard: some View {
        HIGCard(padding: 14) {
            VStack(alignment: .leading, spacing: 12) {
                HStack {
                    Text("采集方式")
                        .font(.subheadline.weight(.medium))
                    Spacer()
                    HIGBadgePill(
                        text: sourceHeaderBadgeText,
                        foreground: isActiveCaptureRunning ? Color.green : Color.cyan,
                        background: (isActiveCaptureRunning ? Color.green : Color.cyan).opacity(0.15)
                    )
                }

                Picker("采集方式", selection: Binding(
                    get: { coordinator.videoSourceMode },
                    set: { coordinator.updateVideoSourceMode($0) }
                )) {
                    ForEach(VideoSourceMode.allCases) { mode in
                        Text(localizedUIString(mode.shortTitle)).tag(mode)
                    }
                }
                .pickerStyle(.segmented)
            }
        }
    }

    private var isActiveCaptureRunning: Bool {
        if coordinator.videoSourceMode == .systemAudioOnly {
            return coordinator.isSessionActive && coordinator.videoEnabled && coordinator.isBroadcastReceiving
        }
        return coordinator.videoTelemetry.active
    }

    private var sourceHeaderBadgeText: String {
        switch coordinator.videoSourceMode {
        case .camera:
            return coordinator.videoTelemetry.active
                ? localizedUIFormat("推流中 · UDP %d", coordinator.activeVideoPort)
                : localizedUIString("H.264 硬件编码")
        case .screenBroadcast:
            return coordinator.isBroadcastReceiving
                ? localizedUIFormat("录屏推送中 · UDP %d", coordinator.activeVideoPort)
                : localizedUIString("ReplayKit 录屏")
        case .systemAudioOnly:
            return coordinator.isBroadcastReceiving
                ? localizedUIString("系统声音推送中 · 48kHz")
                : localizedUIString("仅采集系统声音")
        }
    }

    private func cameraPreviewCard(previewHeight: CGFloat) -> some View {
        HIGCard(padding: 12) {
            ZStack {
                if coordinator.cameraPermission == .denied {
                    VStack(spacing: 12) {
                        Image(systemName: "camera.fill")
                            .font(.system(size: 32))
                            .foregroundStyle(.secondary)
                        Text("未获得相机访问权限")
                            .font(.subheadline.weight(.semibold))
                        Text("请前往系统设置开启相机权限以启用摄像头预览与推流")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .multilineTextAlignment(.center)
                            .lineSpacing(3)
                        Button("前往系统设置") {
                            coordinator.openSystemSettings()
                        }
                        .buttonStyle(.borderedProminent)
                        .controlSize(.small)
                    }
                    .padding(24)
                    .frame(maxWidth: .infinity, minHeight: previewHeight)
                    .background(Color(.tertiarySystemFill), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
                } else {
                    CameraPreviewView(cameraService: coordinator.cameraCapture)
                        .frame(maxWidth: .infinity)
                        .frame(height: previewHeight)
                        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
                        .overlay(alignment: .topLeading) {
                            HStack(spacing: 6) {
                                Circle()
                                    .fill(coordinator.videoTelemetry.active ? Color.red : Color.green)
                                    .frame(width: 7, height: 7)
                                Text(cameraOverlayStatusText)
                                    .font(.caption2.weight(.semibold).monospacedDigit())
                                    .foregroundStyle(.white)
                            }
                            .padding(.horizontal, 10)
                            .padding(.vertical, 6)
                            .background(Color.black.opacity(0.58), in: Capsule())
                            .padding(10)
                        }
                        .overlay(alignment: .topTrailing) {
                            HStack(spacing: 8) {
                                if coordinator.selectedCameraLens?.supportsTorch == true {
                                    Button {
                                        coordinator.toggleTorch()
                                    } label: {
                                        Image(systemName: coordinator.torchEnabled ? "flashlight.on.fill" : "flashlight.off.fill")
                                            .font(.system(size: 14, weight: .semibold))
                                            .foregroundStyle(coordinator.torchEnabled ? Color.yellow : Color.white)
                                            .frame(width: 34, height: 34)
                                            .background(Color.black.opacity(0.58), in: Circle())
                                    }
                                    .buttonStyle(.plain)
                                }

                                Button {
                                    coordinator.flipCamera()
                                } label: {
                                    Image(systemName: "arrow.triangle.2.circlepath.camera.fill")
                                        .font(.system(size: 14, weight: .semibold))
                                        .foregroundStyle(.white)
                                        .frame(width: 34, height: 34)
                                        .background(Color.black.opacity(0.58), in: Circle())
                                }
                                .buttonStyle(.plain)
                            }
                            .padding(10)
                        }
                        .overlay(alignment: .bottom) {
                            if !coordinator.availableCameraLenses.isEmpty {
                                HStack(spacing: 6) {
                                    ForEach(coordinator.availableCameraLenses) { lens in
                                        let selected = coordinator.selectedCameraLens?.id == lens.id
                                        Button {
                                            coordinator.selectCameraLens(lens)
                                        } label: {
                                            Text(lens.shortName)
                                                .font(.caption2.weight(.semibold))
                                                .foregroundStyle(selected ? Color.black : Color.white)
                                                .padding(.horizontal, 10)
                                                .padding(.vertical, 5)
                                                .background(
                                                    selected ? Color.white : Color.black.opacity(0.58),
                                                    in: Capsule()
                                                )
                                        }
                                        .buttonStyle(.plain)
                                    }
                                }
                                .padding(.bottom, 10)
                            }
                        }
                }
            }
        }
    }

    private var cameraOverlayStatusText: String {
        let tel = coordinator.videoTelemetry
        if tel.active && tel.fps > 0 {
            return localizedUIFormat(
                "LIVE · 实测%d/目标%d fps · %@",
                tel.fps,
                coordinator.videoFps.rawValue,
                AudioBitratePreset.formatMeasuredBitrate(tel.bitrateBps)
            )
        }
        if coordinator.isSessionActive && coordinator.videoEnabled {
            return localizedUIFormat("推流中 · %@ %@", coordinator.videoResolution.label, coordinator.videoFps.label)
        }
        return localizedUIFormat("预览 · %@ %@", coordinator.videoResolution.label, coordinator.videoFps.label)
    }

    private var cameraSettingsCard: some View {
        HIGCard(padding: 0) {
            VStack(spacing: 0) {
                VStack(alignment: .leading, spacing: 10) {
                    HStack {
                        Text("分辨率")
                            .font(.subheadline.weight(.medium))
                        Spacer()
                        Text(coordinator.videoResolution.label)
                            .font(.caption.monospacedDigit().weight(.semibold))
                            .foregroundStyle(.secondary)
                    }
                    Picker("分辨率", selection: Binding(
                        get: { coordinator.videoResolution },
                        set: { coordinator.updateVideoResolution($0) }
                    )) {
                        ForEach(VideoResolutionPreset.allCases) { preset in
                            Text(preset.label).tag(preset)
                        }
                    }
                    .pickerStyle(.segmented)
                }
                .padding(16)

                HIGCardDivider().padding(.leading, 16)

                VStack(alignment: .leading, spacing: 10) {
                    HStack {
                        Text("帧率")
                            .font(.subheadline.weight(.medium))
                        Spacer()
                        Text(coordinator.videoFps.label)
                            .font(.caption.monospacedDigit().weight(.semibold))
                            .foregroundStyle(.secondary)
                    }
                    Picker("帧率", selection: Binding(
                        get: { coordinator.videoFps },
                        set: { coordinator.updateVideoFps($0) }
                    )) {
                        ForEach(VideoFpsPreset.allCases) { preset in
                            Text(preset.label).tag(preset)
                        }
                    }
                    .pickerStyle(.segmented)
                }
                .padding(16)

                HIGCardDivider().padding(.leading, 16)

                VStack(alignment: .leading, spacing: 10) {
                    HStack {
                        Text("目标码率 (VideoToolbox H.264)")
                            .font(.subheadline.weight(.medium))
                        Spacer()
                        Text(coordinator.videoBitrate.label)
                            .font(.caption.monospacedDigit().weight(.semibold))
                            .foregroundStyle(Color.accentColor)
                    }
                    Picker("目标码率", selection: Binding(
                        get: { coordinator.videoBitrate },
                        set: { coordinator.updateVideoBitrate($0) }
                    )) {
                        ForEach(VideoBitratePreset.allCases) { preset in
                            Text(preset.label).tag(preset)
                        }
                    }
                    .pickerStyle(.segmented)
                }
                .padding(16)

                HIGCardDivider().padding(.leading, 16)

                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("前置摄像头镜像")
                            .font(.subheadline.weight(.medium))
                        Text("仅在使用前置镜头推流时生效")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                    Spacer()
                    Toggle("", isOn: Binding(
                        get: { coordinator.cameraMirrored },
                        set: { coordinator.updateCameraMirrored($0) }
                    ))
                    .labelsHidden()
                    .tint(.green)
                }
                .padding(16)
            }
        }
    }

    private var replayKitBroadcastCard: some View {
        let tel = coordinator.videoTelemetry
        let isAudioOnly = coordinator.videoSourceMode == .systemAudioOnly
        return HIGCard {
            VStack(alignment: .leading, spacing: 16) {
                HStack(spacing: 12) {
                    ZStack {
                        RoundedRectangle(cornerRadius: 12, style: .continuous)
                            .fill(coordinator.isBroadcastReceiving ? Color.red.opacity(0.18) : Color.accentColor.opacity(0.16))
                        Image(systemName: isAudioOnly ? "hifispeaker.fill" : (coordinator.isBroadcastReceiving ? "record.circle.fill" : "rectangle.inset.filled.and.person.filled"))
                            .font(.system(size: 20, weight: .semibold))
                            .foregroundStyle(coordinator.isBroadcastReceiving ? Color.red : Color.accentColor)
                    }
                    .frame(width: 44, height: 44)

                    VStack(alignment: .leading, spacing: 5) {
                        Text(
                            isAudioOnly
                                ? (coordinator.isBroadcastReceiving ? "系统声音采集中" : "仅采集系统声音")
                                : (coordinator.isBroadcastReceiving ? "屏幕录制广播运行中" : "屏幕录制推送")
                        )
                        .font(.headline)

                        Text(replayKitCardSubtitle(telemetry: tel, isAudioOnly: isAudioOnly))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineSpacing(3)
                    }
                }

                HIGCardDivider()

                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 10) {
                        Text("自动弹出权限 & 自动停播")
                            .font(.subheadline.weight(.medium))
                        Spacer()
                        if coordinator.isSessionActive && coordinator.videoEnabled && !coordinator.isBroadcastReceiving {
                            Button("重新弹出权限") {
                                coordinator.triggerSystemBroadcastSheet()
                            }
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(Color.accentColor)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 6)
                            .background(Color(.tertiarySystemFill), in: Capsule())
                        }
                    }

                    Text(
                        SystemBroadcastPicker.isExtensionInstalled
                            ? "点击下方「开始串流」或开启采集开关时会自动弹出系统录屏权限确认；关闭采集或停止串流时会自动结束系统录屏广播。"
                            : "当前安装包未包含录屏扩展（若用侧载工具移除了 App Extension，请保留扩展重新签名）。"
                    )
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineSpacing(3)
                }

                if !isAudioOnly {
                    HIGCardDivider()

                    VStack(alignment: .leading, spacing: 8) {
                        HStack(spacing: 12) {
                            Text("录屏时同时采集手机系统声音")
                                .font(.subheadline.weight(.medium))
                            Spacer()
                            Toggle("", isOn: Binding(
                                get: { coordinator.broadcastSystemAudioEnabled },
                                set: { coordinator.updateBroadcastSystemAudioEnabled($0) }
                            ))
                            .labelsHidden()
                            .tint(.green)
                        }
                        Text("将 ReplayKit 捕获的整机 App 音频（.audioApp）直接送入主音频通道发往电脑。")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineSpacing(3)
                    }
                } else if coordinator.micEnabled {
                    HIGCardDivider()
                    Text("提示：当前同时开启了无线麦克风；若希望电脑端仅收到本机 App 系统声音，请在「串流」页关闭无线麦克风开关。")
                        .font(.caption)
                        .foregroundStyle(.orange)
                        .lineSpacing(3)
                }
            }
        }
    }

    private func replayKitCardSubtitle(telemetry: VideoStreamTelemetry, isAudioOnly: Bool) -> String {
        if isAudioOnly {
            if coordinator.isBroadcastReceiving {
                return localizedUIString("正在将本机 App 声音（48kHz .audioApp）推流至电脑，已跳过视频编码以降低耗电")
            }
            return localizedUIString("通过 ReplayKit 仅采集本机 App 声音并跳过视频 H.264 编码，无额外视频带宽占用")
        }
        if coordinator.isBroadcastReceiving {
            return "\(telemetry.resolutionLabel) · \(telemetry.fps) fps · \(AudioBitratePreset.formatMeasuredBitrate(telemetry.bitrateBps))"
        }
        return localizedUIString("通过 ReplayKit 实时推送整机画面与可选系统音频")
    }

    private var videoMasterToggleCard: some View {
        HIGCard {
            VStack(alignment: .leading, spacing: 14) {
                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text(localizedUIString(coordinator.videoSourceMode == .systemAudioOnly ? "启用系统声音采集" : "启用视频采集推流"))
                            .font(.headline)
                        Text(
                            coordinator.videoEnabled
                                ? (coordinator.isSessionActive ? "已随主串流同步运行，关闭即自动停止" : "已启用，点击下方开始串流后生效")
                                : "开启后将随主串流开关同步采集推流"
                        )
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    }
                    Spacer()
                    Toggle("", isOn: Binding(
                        get: { coordinator.videoEnabled },
                        set: { coordinator.updateVideoEnabled($0) }
                    ))
                    .labelsHidden()
                    .tint(.green)
                }

                Button {
                    if !coordinator.isSessionActive && !coordinator.videoEnabled {
                        coordinator.updateVideoEnabled(true)
                    }
                    coordinator.toggleMainStreaming()
                } label: {
                    HStack(spacing: 8) {
                        Image(systemName: coordinator.isSessionActive ? "stop.fill" : "play.fill")
                            .font(.subheadline.weight(.bold))
                        Text(coordinator.isSessionActive ? "停止串流" : "开始串流")
                            .font(.body.weight(.semibold))
                    }
                    .foregroundStyle(.white)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 14)
                    .background(
                        coordinator.isSessionActive ? Color.red : Color.accentColor,
                        in: RoundedRectangle(cornerRadius: 14, style: .continuous)
                    )
                }
                .buttonStyle(.plain)
            }
        }
    }
}

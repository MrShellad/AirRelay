import SwiftUI

/// Tab 1: Stream ("串流") — unified Apple HIG layout:
/// 1. Hero status & target card (device summary, status pill, and master Start/Stop button)
/// 2. Audio Capture card ("音频采集": Microphone | System Audio | Mixed)
/// 3. Video Stream card ("视频流": Camera | Screen Broadcast with preview thumbnail)
/// 4. Speaker card ("扬声器": PC audio receive output & volume)
struct StreamTabView: View {
    @ObservedObject var coordinator: AirRelayCoordinator
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @State private var showRemoteRoutingSheet = false

    var body: some View {
        let streaming = coordinator.snapshot?.streaming ?? .empty
        let receiving = coordinator.snapshot?.receiving ?? .empty

        VStack(spacing: 14) {
            if coordinator.isPausedByInterruption {
                interruptionBanner
            }
            if let notice = coordinator.powerSavingNotice {
                powerSavingBanner(message: notice)
            }
            if coordinator.isSessionCurrentlyIdle {
                idleStandbyStrip
            }

            if horizontalSizeClass == .regular {
                HStack(alignment: .top, spacing: 18) {
                    VStack(spacing: 14) {
                        heroStatusCard(streaming: streaming, receiving: receiving)
                        audioCaptureCard(streaming: streaming)
                    }
                    .frame(maxWidth: .infinity)

                    VStack(spacing: 14) {
                        videoStreamCard
                        speakerCard(receiving: receiving)
                    }
                    .frame(maxWidth: .infinity)
                }
            } else {
                heroStatusCard(streaming: streaming, receiving: receiving)
                audioCaptureCard(streaming: streaming)
                videoStreamCard
                speakerCard(receiving: receiving)
            }
        }
        .sheet(isPresented: $showRemoteRoutingSheet) {
            RemoteRoutingSheetView(coordinator: coordinator)
        }
    }

    // MARK: - Banners

    private func powerSavingBanner(message: String) -> some View {
        HIGCard(padding: 14) {
            HStack(alignment: .top, spacing: 10) {
                Image(systemName: "leaf.fill")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(.green)
                    .padding(.top, 2)

                VStack(alignment: .leading, spacing: 3) {
                    Text("已进入省电状态")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(.green)
                    Text(message)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineSpacing(3)
                }

                Spacer()

                Button("忽略") {
                    coordinator.dismissPowerSavingNotice()
                }
                .font(.caption.weight(.semibold))
                .foregroundStyle(.secondary)
            }
        }
    }

    private var idleStandbyStrip: some View {
        HIGCard(padding: 13) {
            HStack(spacing: 10) {
                Image(systemName: "moon.zzz.fill")
                    .font(.subheadline)
                    .foregroundStyle(Color.accentColor)
                Text("串流待命中")
                    .font(.caption.weight(.medium))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                Spacer()
                if let countdown = coordinator.formattedIdleCountdown {
                    HIGBadgePill(
                        text: localizedUIFormat("%@ 后省电", countdown),
                        foreground: Color.accentColor,
                        background: Color.accentColor.opacity(0.14)
                    )
                }
            }
        }
    }

    private var interruptionBanner: some View {
        HIGCard(padding: 14) {
            HStack(spacing: 10) {
                Image(systemName: "phone.fill")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(.orange)

                Text(
                    coordinator.autoResumeAfterInterruption
                        ? "通话 / 语音避让中 · 结束后自动恢复"
                        : "通话 / 语音避让中"
                )
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(.orange)

                Spacer()
            }
        }
    }

    // MARK: - 1. Hero Status & Target Card

    private func heroStatusCard(
        streaming: IosStreamingStatus,
        receiving: IosReceivingStatus
    ) -> some View {
        let sendTargets = coordinator.sendTargetDevices
        let receiveSources = coordinator.receiveSourceDevices
        let hasAnyRoute = !sendTargets.isEmpty || !receiveSources.isEmpty

        return HIGCard(padding: 16) {
            VStack(spacing: 14) {
                HStack(alignment: .top, spacing: 12) {
                    Button {
                        showRemoteRoutingSheet = true
                    } label: {
                        HStack(alignment: .center, spacing: 12) {
                            DeviceKindIconView(
                                kind: coordinator.selectedTargetDevice?.resolvedDeviceKind ?? .unknown,
                                boxSize: 40,
                                iconSize: 20,
                                cornerRadius: 10,
                                foreground: .primary,
                                background: Color(.tertiarySystemFill)
                            )

                            VStack(alignment: .leading, spacing: 5) {
                                if let target = coordinator.selectedTargetDevice, hasAnyRoute {
                                    let targetName = coordinator.displayName(for: target)
                                    Text(
                                        coordinator.enabledRemoteServices.count > 1
                                            ? localizedUIFormat("%@ 等 %d 台", targetName, coordinator.enabledRemoteServices.count)
                                            : targetName
                                    )
                                    .font(.headline)
                                    .foregroundStyle(.primary)
                                    .lineLimit(1)

                                    HStack(spacing: 6) {
                                        Text(heroAddressSubtitle(target: target))
                                            .font(.caption.monospacedDigit())
                                            .foregroundStyle(.secondary)
                                            .lineLimit(1)

                                        if !sendTargets.isEmpty {
                                            routingTag(localizedUIFormat("输入 %d", sendTargets.count))
                                        }
                                        if !receiveSources.isEmpty {
                                            routingTag(localizedUIFormat("输出 %d", receiveSources.count))
                                        }
                                    }
                                } else {
                                    Text("未选择目标设备")
                                        .font(.headline)
                                        .foregroundStyle(.primary)
                                        .lineLimit(1)
                                    Text("点击选择输入或输出设备")
                                        .font(.caption)
                                        .foregroundStyle(.secondary)
                                        .lineLimit(1)
                                }
                            }

                            Spacer(minLength: 4)
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)

                    Button {
                        coordinator.showDiagnosticsSheet = true
                    } label: {
                        HStack(spacing: 5) {
                            Circle()
                                .fill(heroStatusDotColor(streaming: streaming, receiving: receiving))
                                .frame(width: 7, height: 7)
                            Text(heroStatusText(streaming: streaming, receiving: receiving))
                                .font(.caption.weight(.semibold).monospacedDigit())
                                .foregroundStyle(.primary)
                                .lineLimit(1)
                        }
                        .padding(.horizontal, 10)
                        .padding(.vertical, 6)
                        .background(Color(.tertiarySystemFill), in: Capsule())
                    }
                    .buttonStyle(.plain)
                }

                Button {
                    coordinator.toggleMainStreaming()
                } label: {
                    HStack(spacing: 8) {
                        Image(systemName: coordinator.isSessionActive ? "stop.fill" : "play.fill")
                            .font(.subheadline.weight(.bold))
                        Text(localizedUIString(coordinator.isSessionActive ? "停止串流" : "开始串流"))
                            .font(.body.weight(.semibold))
                    }
                    .foregroundStyle(.white)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 14)
                    .background(
                        coordinator.isSessionActive ? Color.red : Color.accentColor,
                        in: RoundedRectangle(cornerRadius: 13, style: .continuous)
                    )
                }
                .buttonStyle(.plain)
            }
        }
    }

    private func heroAddressSubtitle(target: IosPairedDevice) -> String {
        let hostOnly = target.address.split(separator: ":").first.map(String.init) ?? target.address
        if coordinator.isSessionActive, let ms = coordinator.effectiveLatencyMs {
            return "\(hostOnly) · \(ms) ms"
        }
        return hostOnly
    }

    private func routingTag(_ text: String) -> some View {
        Text(text)
            .font(.caption2.weight(.semibold).monospacedDigit())
            .foregroundStyle(.secondary)
            .padding(.horizontal, 7)
            .padding(.vertical, 2)
            .background(Color(.tertiarySystemFill), in: Capsule())
            .lineLimit(1)
            .fixedSize(horizontal: true, vertical: false)
    }

    private func heroStatusDotColor(
        streaming: IosStreamingStatus,
        receiving: IosReceivingStatus
    ) -> Color {
        guard coordinator.isSessionActive else {
            return Color.secondary.opacity(0.65)
        }
        if coordinator.isPausedByInterruption {
            return .orange
        }
        if coordinator.isWaitingForPeerConnection {
            return .orange
        }
        if streaming.active {
            switch streaming.status {
            case "connecting", "reconnecting":
                return .orange
            case "rejected_unpaired":
                return .red
            default:
                return .green
            }
        }
        if receiving.active || coordinator.videoTelemetry.active || coordinator.isBroadcastReceiving {
            return .green
        }
        return .green
    }

    private func heroStatusText(
        streaming: IosStreamingStatus,
        receiving: IosReceivingStatus
    ) -> String {
        guard coordinator.isSessionActive else {
            return localizedUIString("待机中")
        }
        if coordinator.isPausedByInterruption {
            return localizedUIString("避让中")
        }
        if coordinator.isWaitingForPeerConnection {
            return localizedUIString("等待连接")
        }
        if streaming.active {
            switch streaming.status {
            case "connecting": return localizedUIString("连接中")
            case "reconnecting": return localizedUIString("重连中")
            case "rejected_unpaired": return localizedUIString("未配对")
            default: return localizedUIString("串流中")
            }
        }
        if receiving.active || coordinator.videoTelemetry.active || coordinator.isBroadcastReceiving {
            return localizedUIString("串流中")
        }
        return localizedUIString("待命中")
    }

    // MARK: - 2. Audio Capture Card ("音频采集": Mic | System Audio | Mixed)

    private func audioCaptureCard(streaming: IosStreamingStatus) -> some View {
        let mode = coordinator.audioCaptureMode
        let isAudioActive = coordinator.isSessionActive && coordinator.micEnabled
            && (streaming.active || (mode.usesSystemAudio && coordinator.isBroadcastReceiving))

        return HIGCard(padding: 16) {
            VStack(alignment: .leading, spacing: 14) {
                HStack(spacing: 10) {
                    Image(systemName: coordinator.micEnabled ? "mic.fill" : "mic.slash.fill")
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle(coordinator.micEnabled ? Color.primary : Color.secondary)
                        .frame(width: 22)

                    Text("音频采集")
                        .font(.headline)

                    HIGBadgePill(
                        text: coordinator.selectedBitrate.isHiRes24Bit
                            ? "Hi-Res 24-bit"
                            : coordinator.selectedBitrate.shortLabel,
                        foreground: coordinator.selectedBitrate.isHiRes24Bit ? Color.orange : Color.accentColor,
                        background: (coordinator.selectedBitrate.isHiRes24Bit ? Color.orange : Color.accentColor).opacity(0.14)
                    )

                    Spacer()

                    Toggle("", isOn: Binding(
                        get: { coordinator.micEnabled },
                        set: { enabled in
                            withAnimation(.easeInOut(duration: 0.2)) {
                                coordinator.updateMicEnabled(enabled)
                            }
                        }
                    ))
                    .labelsHidden()
                    .tint(.green)
                }

                if coordinator.micEnabled {
                    VStack(alignment: .leading, spacing: 14) {
                        Picker("音频采集源", selection: Binding(
                            get: { coordinator.audioCaptureMode },
                            set: { newMode in
                                withAnimation(.easeInOut(duration: 0.2)) {
                                    coordinator.updateAudioCaptureMode(newMode)
                                }
                            }
                        )) {
                            ForEach(AudioCaptureMode.allCases) { option in
                                Text(localizedUIString(option.shortTitle)).tag(option)
                            }
                        }
                        .pickerStyle(.segmented)

                        if mode.usesMicrophone {
                            HStack(spacing: 10) {
                                Text("输入设备")
                                    .font(.subheadline.weight(.medium))
                                Spacer()

                                Menu {
                                    if coordinator.availableInputDevices.isEmpty {
                                        Text("未检测到可选麦克风")
                                    } else {
                                        ForEach(coordinator.availableInputDevices) { option in
                                            Button {
                                                coordinator.selectInputDevice(option)
                                            } label: {
                                                Label(
                                                    option.name,
                                                    systemImage: coordinator.selectedInputDeviceId == option.id
                                                        ? "checkmark"
                                                        : option.symbolName
                                                )
                                            }
                                        }
                                    }
                                    Divider()
                                    Button {
                                        coordinator.refreshInputDevices()
                                    } label: {
                                        Label("刷新麦克风列表", systemImage: "arrow.clockwise")
                                    }
                                } label: {
                                    HStack(spacing: 4) {
                                        Text(coordinator.selectedInputDeviceName)
                                            .font(.caption.weight(.semibold))
                                            .lineLimit(1)
                                        Image(systemName: "chevron.up.chevron.down")
                                            .font(.system(size: 10, weight: .semibold))
                                    }
                                    .foregroundStyle(.primary)
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 7)
                                    .background(Color(.tertiarySystemFill), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                                }
                            }

                            HStack(spacing: 10) {
                                Text("语音降噪")
                                    .font(.subheadline.weight(.medium))
                                Spacer()
                                Picker("语音降噪", selection: Binding(
                                    get: { coordinator.denoiseLevel },
                                    set: { coordinator.updateDenoiseLevel($0) }
                                )) {
                                    ForEach(DenoiseLevelPreset.allCases) { level in
                                        Text(level.label).tag(level)
                                    }
                                }
                                .pickerStyle(.segmented)
                                .frame(maxWidth: 196)
                            }
                        }

                        if mode.usesSystemAudio {
                            HStack(spacing: 10) {
                                Text(localizedUIString(coordinator.isBroadcastReceiving ? "系统内录运行中 · 48kHz" : "系统内录（ReplayKit）"))
                                    .font(.caption.weight(.medium))
                                    .foregroundStyle(coordinator.isBroadcastReceiving ? Color.green : Color.secondary)
                                    .lineLimit(1)

                                Spacer()

                                if coordinator.isSessionActive && !coordinator.isBroadcastReceiving {
                                    Button("授权内录") {
                                        coordinator.triggerSystemBroadcastSheet()
                                    }
                                    .font(.caption.weight(.semibold))
                                    .foregroundStyle(.white)
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 6)
                                    .background(Color.accentColor, in: Capsule())
                                    .buttonStyle(.plain)
                                }
                            }
                        }

                        // Compact dual-bar L/R level meter (minimal vertical footprint in standby)
                        VStack(spacing: 6) {
                            compactLevelRow(
                                label: "L",
                                level: isAudioActive ? streaming.levelL : 0,
                                activeColor: .green
                            )
                            compactLevelRow(
                                label: "R",
                                level: isAudioActive ? streaming.levelR : 0,
                                activeColor: .green
                            )
                        }

                        if mode.usesMicrophone {
                            VStack(spacing: 6) {
                                HStack {
                                    Text("输入增益调节")
                                        .font(.caption)
                                        .foregroundStyle(.secondary)
                                    Spacer()
                                    Text("\(Int(coordinator.micGainPercent))% (\(coordinator.micGainDbText))")
                                        .font(.caption.monospacedDigit().weight(.semibold))
                                        .foregroundStyle(Color.accentColor)
                                        .lineLimit(1)
                                        .fixedSize(horizontal: true, vertical: false)
                                }

                                HStack(spacing: 10) {
                                    Image(systemName: "mic.fill")
                                        .font(.caption.weight(.semibold))
                                        .foregroundStyle(.primary)
                                        .frame(width: 18)

                                    Slider(
                                        value: Binding(
                                            get: { coordinator.micGainPercent },
                                            set: { coordinator.updateMicGainPercent($0) }
                                        ),
                                        in: 0...150,
                                        step: 5
                                    )
                                    .tint(Color.accentColor)
                                    .padding(.vertical, 2)
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // MARK: - 3. Video Stream Card ("视频流": Camera | Screen Broadcast)

    private var videoStreamCard: some View {
        let tel = coordinator.videoTelemetry
        let isLive = coordinator.videoEnabled && (tel.active || (coordinator.videoSourceMode == .screenBroadcast && coordinator.isBroadcastReceiving))

        return HIGCard(padding: 16) {
            VStack(alignment: .leading, spacing: 14) {
                HStack(spacing: 10) {
                    Image(systemName: coordinator.videoEnabled ? "video.fill" : "video.slash.fill")
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle(coordinator.videoEnabled ? Color.primary : Color.secondary)
                        .frame(width: 22)

                    Text("视频流")
                        .font(.headline)

                    if isLive {
                        HIGBadgePill(
                            text: tel.fps > 0 ? "\(tel.fps) fps" : "H.264",
                            foreground: .green,
                            background: Color.green.opacity(0.15)
                        )
                    }

                    Spacer()

                    Toggle("", isOn: Binding(
                        get: { coordinator.videoEnabled },
                        set: { enabled in
                            withAnimation(.easeInOut(duration: 0.2)) {
                                coordinator.updateVideoEnabled(enabled)
                            }
                        }
                    ))
                    .labelsHidden()
                    .tint(.green)
                }

                Picker("采集源", selection: Binding(
                    get: { coordinator.videoSourceMode },
                    set: { coordinator.updateVideoSourceMode($0) }
                )) {
                    ForEach(VideoSourceMode.allCases) { mode in
                        Text(localizedUIString(mode.shortTitle)).tag(mode)
                    }
                }
                .pickerStyle(.segmented)

                if coordinator.videoEnabled {
                    HStack(spacing: 12) {
                        videoPreviewThumbnail

                        VStack(alignment: .leading, spacing: 4) {
                            Text(videoCardPrimaryDetail)
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(.primary)
                                .lineLimit(1)

                            Text(videoCardSecondaryDetail(telemetry: tel))
                                .font(.caption2.monospacedDigit())
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                        }

                        Spacer(minLength: 4)

                        if coordinator.videoSourceMode == .screenBroadcast
                            && coordinator.isSessionActive
                            && !coordinator.isBroadcastReceiving {
                            Button("授权录屏") {
                                coordinator.triggerSystemBroadcastSheet()
                            }
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(.white)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 7)
                            .background(Color.accentColor, in: Capsule())
                            .buttonStyle(.plain)
                        } else {
                            Button {
                                coordinator.currentTab = .video
                            } label: {
                                HStack(spacing: 3) {
                                    Text("预览与调节")
                                    Image(systemName: "chevron.forward")
                                        .font(.system(size: 10, weight: .bold))
                                }
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(Color.accentColor)
                                .padding(.horizontal, 10)
                                .padding(.vertical, 7)
                                .background(Color(.tertiarySystemFill), in: Capsule())
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
            }
        }
    }

    private var videoPreviewThumbnail: some View {
        ZStack {
            RoundedRectangle(cornerRadius: 9, style: .continuous)
                .fill(Color.black.opacity(0.85))

            if coordinator.videoSourceMode == .camera && coordinator.cameraPermission == .granted && coordinator.isSessionActive {
                CameraPreviewView(cameraService: coordinator.cameraCapture)
                    .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
            } else {
                Image(systemName: coordinator.videoSourceMode == .camera ? "camera.fill" : "record.circle")
                    .font(.system(size: 16, weight: .semibold))
                    .foregroundStyle(coordinator.isBroadcastReceiving ? Color.green : Color.white.opacity(0.82))
            }
        }
        .frame(width: 56, height: 38)
        .allowsHitTesting(false)
    }

    private var videoCardPrimaryDetail: String {
        switch coordinator.videoSourceMode {
        case .camera:
            return localizedUIFormat(
                "%@ · %@ %@",
                localizedUIString(coordinator.selectedCameraLens?.shortName ?? "主摄"),
                coordinator.videoResolution.label,
                coordinator.videoFps.label
            )
        case .screenBroadcast:
            return localizedUIString(coordinator.isBroadcastReceiving ? "屏幕广播推送中" : "屏幕录制")
        }
    }

    private func videoCardSecondaryDetail(telemetry: VideoStreamTelemetry) -> String {
        if telemetry.active && telemetry.bitrateBps > 0 {
            return localizedUIFormat("%@ · %d 帧", AudioBitratePreset.formatMeasuredBitrate(telemetry.bitrateBps), telemetry.framesSent)
        }
        return localizedUIFormat("%@ · UDP %d", coordinator.videoBitrate.label, coordinator.activeVideoPort)
    }

    // MARK: - 4. Speaker Card ("扬声器")

    private func speakerCard(receiving: IosReceivingStatus) -> some View {
        HIGCard(padding: 16) {
            VStack(alignment: .leading, spacing: 14) {
                HStack(spacing: 10) {
                    Image(systemName: coordinator.playbackEnabled ? "speaker.wave.2.fill" : "speaker.slash.fill")
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle(coordinator.playbackEnabled ? Color.primary : Color.secondary)
                        .frame(width: 22)

                    Text("扬声器")
                        .font(.headline)

                    if coordinator.isSessionActive && receiving.active {
                        HIGBadgePill(
                            text: receiving.codec ?? "LIVE",
                            foreground: .green,
                            background: Color.green.opacity(0.15)
                        )
                    }

                    Spacer()

                    Toggle("", isOn: Binding(
                        get: { coordinator.playbackEnabled },
                        set: { enabled in
                            withAnimation(.easeInOut(duration: 0.2)) {
                                coordinator.updatePlaybackEnabled(enabled)
                            }
                        }
                    ))
                    .labelsHidden()
                    .tint(.green)
                }

                if coordinator.playbackEnabled {
                    VStack(spacing: 14) {
                        HStack(spacing: 8) {
                            Image(systemName: "speaker.wave.2.fill")
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(.primary)
                                .frame(width: 18)

                            Text("输出设备")
                                .font(.subheadline.weight(.medium))

                            Spacer()

                            Menu {
                                ForEach(AudioOutputRoutePreference.allCases) { pref in
                                    Button {
                                        coordinator.updateOutputRoutePreference(pref)
                                    } label: {
                                        Label(
                                            localizedUIString(pref.title),
                                            systemImage: coordinator.outputRoutePreference == pref
                                                ? "checkmark"
                                                : pref.symbolName
                                        )
                                    }
                                }
                            } label: {
                                HStack(spacing: 4) {
                                    Text(localizedUIString(coordinator.activeOutputDeviceName))
                                        .font(.caption.weight(.semibold))
                                        .lineLimit(1)
                                    Image(systemName: "chevron.up.chevron.down")
                                        .font(.system(size: 10, weight: .semibold))
                                }
                                .foregroundStyle(.primary)
                                .padding(.horizontal, 10)
                                .padding(.vertical, 7)
                                .background(Color(.tertiarySystemFill), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                            }

                            SystemAudioRoutePicker()
                                .frame(width: 30, height: 30)
                                .background(Color(.tertiarySystemFill), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                        }

                        if coordinator.isSessionActive && receiving.active {
                            VStack(spacing: 6) {
                                compactLevelRow(label: "L", level: receiving.levelL, activeColor: Color.accentColor)
                                compactLevelRow(label: "R", level: receiving.levelR, activeColor: Color.accentColor)
                            }
                        }

                        VStack(spacing: 6) {
                            HStack {
                                Text("监听音量")
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                                Spacer()
                                Text("\(Int(coordinator.playbackGainPercent))% (\(coordinator.playbackGainDbText))")
                                    .font(.caption.monospacedDigit().weight(.semibold))
                                    .foregroundStyle(coordinator.playbackMuted ? Color.orange : Color.accentColor)
                                    .lineLimit(1)
                                    .fixedSize(horizontal: true, vertical: false)
                            }

                            HStack(spacing: 10) {
                                Button {
                                    coordinator.updatePlaybackMuted(!coordinator.playbackMuted)
                                } label: {
                                    Image(systemName: coordinator.playbackMuted ? "speaker.slash.fill" : "speaker.wave.2.fill")
                                        .font(.caption.weight(.semibold))
                                        .foregroundStyle(coordinator.playbackMuted ? Color.orange : Color.primary)
                                        .frame(width: 18)
                                }
                                .buttonStyle(.plain)

                                Slider(
                                    value: Binding(
                                        get: { coordinator.playbackGainPercent },
                                        set: { coordinator.updatePlaybackGainPercent($0) }
                                    ),
                                    in: 0...200,
                                    step: 5
                                )
                                .tint(Color.accentColor)
                                .disabled(coordinator.playbackMuted)
                                .padding(.vertical, 2)
                            }
                        }
                    }
                }
            }
        }
    }

    // MARK: - Shared Compact Meter

    private func compactLevelRow(label: String, level: Float, activeColor: Color) -> some View {
        let ratio = AudioLevelMeterView.perceptualRatio(for: level)
        return HStack(spacing: 8) {
            Text(label)
                .font(.caption2.monospaced())
                .foregroundStyle(.secondary)
                .frame(width: 12, alignment: .leading)
            GeometryReader { proxy in
                ZStack(alignment: .leading) {
                    Capsule().fill(Color(.systemFill))
                    Capsule()
                        .fill(ratio > 0.88 ? Color.orange : activeColor)
                        .frame(width: max(0, proxy.size.width * ratio))
                        .animation(.linear(duration: 0.08), value: ratio)
                }
            }
            .frame(height: 5)
            Text(AudioLevelMeterView.dbfsLabel(for: level))
                .font(.caption2.monospacedDigit())
                .foregroundStyle(.secondary)
                .lineLimit(1)
                .minimumScaleFactor(0.85)
                .frame(width: 60, alignment: .trailing)
        }
        .frame(height: 16)
    }
}

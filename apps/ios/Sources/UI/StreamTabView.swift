import SwiftUI

/// Tab 1: Stream ("串流") — target summary, wireless mic (with hardware input selector),
/// PC-to-iPhone receive playback card, and master stream switch.
struct StreamTabView: View {
    @ObservedObject var coordinator: AirRelayCoordinator
    @State private var showRemoteRoutingSheet = false

    var body: some View {
        let streaming = coordinator.snapshot?.streaming ?? .empty
        let receiving = coordinator.snapshot?.receiving ?? .empty

        VStack(spacing: 16) {
            if coordinator.isPausedByInterruption {
                interruptionBanner
            }
            if let notice = coordinator.powerSavingNotice {
                powerSavingBanner(message: notice)
            }
            if coordinator.isSessionCurrentlyIdle {
                idleStandbyStrip
            }
            targetSummaryCard
            microphoneCard(streaming: streaming)
            videoCaptureCard
            pcAudioReceiveCard(receiving: receiving)
            pipelineSummaryStrip(streaming: streaming)
        }
        .sheet(isPresented: $showRemoteRoutingSheet) {
            RemoteRoutingSheetView(coordinator: coordinator)
        }
    }

    private func powerSavingBanner(message: String) -> some View {
        HIGCard(padding: 14) {
            VStack(alignment: .leading, spacing: 10) {
                HStack(alignment: .top, spacing: 10) {
                    ZStack {
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .fill(Color.green.opacity(0.18))
                        Image(systemName: "leaf.fill")
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(.green)
                    }
                    .frame(width: 28, height: 28)

                    VStack(alignment: .leading, spacing: 4) {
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
    }

    private var idleStandbyStrip: some View {
        HIGCard(padding: 13) {
            HStack(spacing: 10) {
                Image(systemName: "moon.zzz.fill")
                    .font(.subheadline)
                    .foregroundStyle(.cyan)
                Text("串流待命中")
                    .font(.caption.weight(.medium))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                Spacer()
                if let countdown = coordinator.formattedIdleCountdown {
                    HIGBadgePill(
                        text: localizedUIFormat("%@ 后省电", countdown),
                        foreground: .cyan,
                        background: Color.cyan.opacity(0.15)
                    )
                }
            }
        }
    }

    private var interruptionBanner: some View {
        HIGCard(padding: 14) {
            HStack(spacing: 12) {
                ZStack {
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .fill(Color.orange.opacity(0.18))
                    Image(systemName: "phone.fill")
                        .font(.system(size: 14, weight: .semibold))
                        .foregroundStyle(.orange)
                }
                .frame(width: 28, height: 28)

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

    private var targetSummaryCard: some View {
        let sendTargets = coordinator.sendTargetDevices
        let receiveSources = coordinator.receiveSourceDevices
        let hasAnyRoute = !sendTargets.isEmpty || !receiveSources.isEmpty

        return Button {
            showRemoteRoutingSheet = true
        } label: {
            HIGCard(padding: 16) {
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 10) {
                        DeviceKindIconView(
                            kind: coordinator.selectedTargetDevice?.resolvedDeviceKind ?? .unknown,
                            boxSize: 24,
                            iconSize: 13,
                            cornerRadius: 7,
                            foreground: Color.accentColor,
                            background: Color.accentColor.opacity(0.16)
                        )

                        Text("输入轨与输出轨")
                            .font(.caption.weight(.medium))
                            .foregroundStyle(.secondary)

                        Spacer()

                        HStack(spacing: 4) {
                            Text(hasAnyRoute ? "选择" : "去选择")
                            Image(systemName: "chevron.up.chevron.down")
                                .font(.system(size: 10, weight: .bold))
                        }
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(Color.accentColor)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 5)
                        .background(Color(.tertiarySystemFill), in: Capsule())
                    }

                    if let target = coordinator.selectedTargetDevice, hasAnyRoute {
                        let targetName = coordinator.displayName(for: target)
                        HStack(spacing: 8) {
                            Circle()
                                .fill(target.online ? Color.green : Color.secondary.opacity(0.5))
                                .frame(width: 7, height: 7)
                            Text(
                                coordinator.enabledRemoteServices.count > 1
                                    ? localizedUIFormat("%@ 等 %d 台", targetName, coordinator.enabledRemoteServices.count)
                                    : "\(targetName) · \(target.address)"
                            )
                            .font(.subheadline.weight(.semibold).monospacedDigit())
                            .foregroundStyle(.primary)
                            .lineLimit(1)

                            Spacer(minLength: 4)

                            if !sendTargets.isEmpty {
                                HIGBadgePill(
                                    text: localizedUIFormat("输入 %d", sendTargets.count),
                                    foreground: Color.accentColor,
                                    background: Color.accentColor.opacity(0.15)
                                )
                            }
                            if !receiveSources.isEmpty {
                                HIGBadgePill(
                                    text: localizedUIFormat("输出 %d", receiveSources.count),
                                    foreground: Color.cyan,
                                    background: Color.cyan.opacity(0.15)
                                )
                            }
                        }
                        .padding(.leading, 34)
                    } else {
                        Text("点击选择作为输入轨或输出轨的已配对设备")
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                            .lineSpacing(3)
                            .padding(.leading, 34)
                    }
                }
            }
        }
        .buttonStyle(.plain)
    }

    private func microphoneCard(streaming: IosStreamingStatus) -> some View {
        HIGCard {
            VStack(alignment: .leading, spacing: 16) {
                HStack(spacing: 10) {
                    Image(systemName: coordinator.micEnabled ? "mic.fill" : "mic.slash")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(coordinator.micEnabled ? Color.accentColor : Color.secondary)
                    Text("高精度无线麦克风")
                        .font(.headline)
                    if coordinator.micEnabled {
                        Text(coordinator.currentMicDbText)
                            .font(.caption2.monospacedDigit().weight(.semibold))
                            .foregroundStyle(streaming.active ? Color.cyan : Color.secondary)
                            .padding(.horizontal, 7)
                            .padding(.vertical, 3)
                            .background(Color(.tertiarySystemFill), in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                    }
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
                    VStack(alignment: .leading, spacing: 16) {
                        // Hardware Microphone Input Selector (Built-in capsules / AirPods / USB-C mics)
                        HStack(spacing: 10) {
                            Image(systemName: "mic.badge.plus")
                                .font(.subheadline)
                                .foregroundStyle(Color.accentColor)
                            Text("输入麦克风")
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
                                .foregroundStyle(Color.accentColor)
                                .padding(.horizontal, 10)
                                .padding(.vertical, 7)
                                .background(Color(.tertiarySystemFill), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                            }
                        }

                        AudioLevelMeterView(
                            history: coordinator.waveformHistory,
                            levelL: streaming.levelL,
                            levelR: streaming.levelR,
                            isActive: coordinator.isSessionActive && streaming.active && coordinator.micEnabled
                        )

                        VStack(spacing: 10) {
                            HStack {
                                Text("输入增益调节")
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                                Spacer()
                                Text("\(Int(coordinator.micGainPercent))% (\(coordinator.micGainDbText))")
                                    .font(.caption.monospacedDigit().weight(.semibold))
                                    .foregroundStyle(Color.accentColor)
                            }

                            Slider(
                                value: Binding(
                                    get: { coordinator.micGainPercent },
                                    set: { coordinator.updateMicGainPercent($0) }
                                ),
                                in: 0...150,
                                step: 5
                            )
                            .tint(Color.accentColor)
                        }
                    }
                }
            }
        }
    }

    private var videoCaptureCard: some View {
        let tel = coordinator.videoTelemetry
        let isAudioOnly = coordinator.videoSourceMode == .systemAudioOnly
        return HIGCard {
            VStack(alignment: .leading, spacing: 16) {
                HStack(spacing: 10) {
                    Image(systemName: coordinator.videoEnabled ? coordinator.videoSourceMode.symbolName : "video.slash")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(coordinator.videoEnabled ? Color.accentColor : Color.secondary)
                    Text("画面与系统音采集")
                        .font(.headline)
                    if coordinator.videoEnabled && (tel.active || (isAudioOnly && coordinator.isBroadcastReceiving)) {
                        HIGBadgePill(
                            text: isAudioOnly ? "系统音" : (tel.fps > 0 ? "\(tel.fps) fps" : "H.264"),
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

                if coordinator.videoEnabled {
                    VStack(alignment: .leading, spacing: 14) {
                        Picker("采集源", selection: Binding(
                            get: { coordinator.videoSourceMode },
                            set: { coordinator.updateVideoSourceMode($0) }
                        )) {
                            ForEach(VideoSourceMode.allCases) { mode in
                                Text(mode.shortTitle).tag(mode)
                            }
                        }
                        .pickerStyle(.segmented)

                        HStack(spacing: 10) {
                            VStack(alignment: .leading, spacing: 4) {
                                Text(videoCardPrimaryDetail)
                                    .font(.caption.weight(.medium))
                                    .foregroundStyle(.primary)
                                    .lineLimit(1)

                                if let secondary = videoCardSecondaryDetail(telemetry: tel) {
                                    Text(secondary)
                                        .font(.caption2.monospacedDigit())
                                        .foregroundStyle(
                                            coordinator.videoSourceMode == .systemAudioOnly && coordinator.micEnabled
                                                ? Color.orange
                                                : Color.secondary
                                        )
                                        .lineLimit(1)
                                }
                            }
                            Spacer()

                            if coordinator.videoSourceMode.usesReplayKitBroadcast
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
                                        Image(systemName: "chevron.right")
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
    }

    private var videoCardPrimaryDetail: String {
        switch coordinator.videoSourceMode {
        case .camera:
            return localizedUIFormat("%@ · %@ %@", coordinator.selectedCameraLens?.name ?? localizedUIString("后置广角"), coordinator.videoResolution.label, coordinator.videoFps.label)
        case .screenBroadcast:
            return localizedUIString(coordinator.isBroadcastReceiving ? "屏幕广播推送中" : "屏幕录制")
        case .systemAudioOnly:
            return localizedUIString(coordinator.isBroadcastReceiving ? "系统声音采集中 · 48kHz" : "仅采集系统声音")
        }
    }

    private func videoCardSecondaryDetail(telemetry: VideoStreamTelemetry) -> String? {
        if coordinator.videoSourceMode == .systemAudioOnly {
            return coordinator.micEnabled ? localizedUIString("关闭麦克风后将发送系统声音") : nil
        }
        if telemetry.active && telemetry.bitrateBps > 0 {
            return localizedUIFormat("%@ · %d 帧", AudioBitratePreset.formatMeasuredBitrate(telemetry.bitrateBps), telemetry.framesSent)
        }
        return localizedUIFormat("%@ · UDP %d", coordinator.videoBitrate.label, coordinator.activeVideoPort)
    }

    private func pcAudioReceiveCard(receiving: IosReceivingStatus) -> some View {
        HIGCard {
            VStack(alignment: .leading, spacing: 16) {
                HStack(spacing: 10) {
                    Image(systemName: coordinator.isSessionActive && receiving.active ? "speaker.wave.2.fill" : "speaker.wave.2")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(coordinator.isSessionActive && receiving.active ? Color.cyan : Color.secondary)
                    Text("接收电脑音频")
                        .font(.headline)
                    if coordinator.isSessionActive && receiving.active {
                        HIGBadgePill(
                            text: receiving.codec ?? "LIVE",
                            foreground: .cyan,
                            background: Color.cyan.opacity(0.15)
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
                    VStack(spacing: 16) {
                        // Output Route Selector (Loud Speaker / Earpiece / Auto + Native iOS AirPlay/Bluetooth Sheet)
                        HStack(spacing: 8) {
                            Image(systemName: coordinator.activeOutputDeviceSymbol)
                                .font(.subheadline)
                                .foregroundStyle(.cyan)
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
                                    Text(coordinator.activeOutputDeviceName)
                                        .font(.caption.weight(.semibold))
                                        .lineLimit(1)
                                    Image(systemName: "chevron.up.chevron.down")
                                        .font(.system(size: 10, weight: .semibold))
                                }
                                .foregroundStyle(.cyan)
                                .padding(.horizontal, 10)
                                .padding(.vertical, 7)
                                .background(Color(.tertiarySystemFill), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                            }

                            SystemAudioRoutePicker()
                                .frame(width: 30, height: 30)
                                .background(Color(.tertiarySystemFill), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                        }

                        if coordinator.isSessionActive && receiving.active {
                            VStack(spacing: 8) {
                                receiveChannelRow(label: "L", level: receiving.levelL)
                                receiveChannelRow(label: "R", level: receiving.levelR)
                            }
                        }

                        HStack(spacing: 12) {
                            Button {
                                coordinator.updatePlaybackMuted(!coordinator.playbackMuted)
                            } label: {
                                Image(systemName: coordinator.playbackMuted ? "speaker.slash.fill" : "speaker.wave.2.fill")
                                    .font(.subheadline.weight(.semibold))
                                    .foregroundStyle(coordinator.playbackMuted ? Color.red : Color.accentColor)
                                    .frame(width: 34, height: 34)
                                    .background(Color(.tertiarySystemFill), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                            }
                            .buttonStyle(.plain)

                            VStack(spacing: 8) {
                                HStack {
                                    Text("监听音量")
                                        .font(.caption)
                                        .foregroundStyle(.secondary)
                                    Spacer()
                                    Text("\(Int(coordinator.playbackGainPercent))% (\(coordinator.playbackGainDbText))")
                                        .font(.caption.monospacedDigit().weight(.semibold))
                                        .foregroundStyle(coordinator.playbackMuted ? Color.red : Color.cyan)
                                }
                                Slider(
                                    value: Binding(
                                        get: { coordinator.playbackGainPercent },
                                        set: { coordinator.updatePlaybackGainPercent($0) }
                                    ),
                                    in: 0...200,
                                    step: 5
                                )
                                .tint(.cyan)
                                .disabled(coordinator.playbackMuted)
                            }
                        }
                    }
                }
            }
        }
    }

    private func receiveChannelRow(label: String, level: Float) -> some View {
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
                        .fill(Color.cyan)
                        .frame(width: max(0, proxy.size.width * ratio))
                        .animation(.linear(duration: 0.08), value: ratio)
                }
            }
            .frame(height: 6)
            Text(AudioLevelMeterView.dbfsLabel(for: level))
                .font(.caption2.monospacedDigit())
                .foregroundStyle(.secondary)
                .frame(width: 48, alignment: .trailing)
        }
    }

    private func pipelineSummaryStrip(streaming: IosStreamingStatus) -> some View {
        Button {
            coordinator.currentTab = .settings
        } label: {
            HIGCard(padding: 15) {
                HStack(spacing: 10) {
                    HIGBadgePill(
                        text: coordinator.encryptedTransport ? "QUIC 加密" : "局域网 UDP 直连",
                        foreground: coordinator.encryptedTransport ? .blue : .green,
                        background: (coordinator.encryptedTransport ? Color.blue : Color.green).opacity(0.15)
                    )
                    HIGBadgePill(
                        text: coordinator.selectedBitrate.isHiRes24Bit
                            ? "Hi-Res 24-bit"
                            : coordinator.selectedBitrate.label,
                        foreground: coordinator.selectedBitrate.isHiRes24Bit ? Color.orange : Color.cyan,
                        background: (coordinator.selectedBitrate.isHiRes24Bit ? Color.orange : Color.cyan).opacity(0.15)
                    )
                    Spacer()
                    if coordinator.isSessionActive, let latency = coordinator.effectiveLatencyMs {
                        Text("\(latency) ms")
                            .font(.caption.monospacedDigit().weight(.semibold))
                            .foregroundStyle(.green)
                    } else if coordinator.isSessionActive, let bps = streaming.measuredBitrateBps {
                        Text(AudioBitratePreset.formatMeasuredBitrate(bps))
                            .font(.caption.monospacedDigit().weight(.semibold))
                            .foregroundStyle(.secondary)
                    } else {
                        Image(systemName: "slider.horizontal.3")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }
            }
        }
        .buttonStyle(.plain)
    }
}

/// Fixed bottom Start/Stop streaming action button mounted via `.safeAreaInset(edge: .bottom)`
/// on the Stream tab so expanding/collapsing cards never shift the primary control.
struct StreamPrimaryActionButton: View {
    @ObservedObject var coordinator: AirRelayCoordinator

    var body: some View {
        Button {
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
            .padding(.vertical, 16)
            .background(
                coordinator.isSessionActive ? Color.red : Color.accentColor,
                in: RoundedRectangle(cornerRadius: 15, style: .continuous)
            )
            .shadow(
                color: (coordinator.isSessionActive ? Color.red : Color.accentColor).opacity(0.28),
                radius: 12,
                x: 0,
                y: 6
            )
        }
        .buttonStyle(.plain)
    }
}

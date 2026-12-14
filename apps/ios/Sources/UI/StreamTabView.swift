import SwiftUI

/// Tab 1: Stream ("串流") — target summary, wireless mic (with hardware input selector),
/// PC-to-iPhone receive playback card, and master stream switch.
struct StreamTabView: View {
    @ObservedObject var coordinator: AirRelayCoordinator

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
            primaryStreamButton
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
                Text("串流待命中 · 随时可开启任意音视频通道")
                    .font(.caption.weight(.medium))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                Spacer()
                if let countdown = coordinator.formattedIdleCountdown {
                    HIGBadgePill(
                        text: "\(countdown) 后省电",
                        foreground: .cyan,
                        background: Color.cyan.opacity(0.15)
                    )
                }
            }
        }
    }

    private var interruptionBanner: some View {
        HIGCard(padding: 14) {
            HStack(alignment: .top, spacing: 12) {
                ZStack {
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .fill(Color.orange.opacity(0.18))
                    Image(systemName: "phone.fill")
                        .font(.system(size: 14, weight: .semibold))
                        .foregroundStyle(.orange)
                }
                .frame(width: 30, height: 30)

                VStack(alignment: .leading, spacing: 6) {
                    Text("正在避让电话 / 语音服务")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(.orange)
                    Text(
                        coordinator.autoResumeAfterInterruption
                            ? "已暂停麦克风采集与电脑音频播放，通话或语音结束后将自动恢复串流。"
                            : "已暂停麦克风采集与电脑音频播放（当前未开启自动恢复）。"
                    )
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineSpacing(3)
                }
            }
        }
    }

    private var targetSummaryCard: some View {
        Button {
            coordinator.currentTab = .devices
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

                        Text("当前串流目标")
                            .font(.caption.weight(.medium))
                            .foregroundStyle(.secondary)

                        Spacer()

                        HStack(spacing: 2) {
                            Text(coordinator.selectedTargetDevice == nil ? "去配对" : "切换")
                            Image(systemName: "chevron.right")
                                .font(.system(size: 10, weight: .bold))
                        }
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(Color.accentColor)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 5)
                        .background(Color(.tertiarySystemFill), in: Capsule())
                    }

                    if let target = coordinator.selectedTargetDevice {
                        HStack(spacing: 6) {
                            Circle()
                                .fill(target.online ? Color.green : Color.secondary.opacity(0.5))
                                .frame(width: 7, height: 7)
                            Text("\(target.displayName) · \(target.address)")
                                .font(.subheadline.weight(.semibold).monospacedDigit())
                                .foregroundStyle(.primary)
                                .lineLimit(1)
                        }
                        .padding(.leading, 34)
                    } else {
                        Text("尚未配对目标设备，点击前往「设备」页完成配对")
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
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 12) {
                        HStack(spacing: 8) {
                            Image(systemName: coordinator.micEnabled ? "mic.fill" : "mic.slash")
                                .font(.subheadline.weight(.semibold))
                                .foregroundStyle(coordinator.micEnabled ? Color.accentColor : Color.secondary)
                            Text("高精度无线麦克风")
                                .font(.headline)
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

                    HStack(spacing: 8) {
                        Text(micSubtitle(streaming: streaming))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineSpacing(3)
                            .lineLimit(2)
                        Spacer()
                        if coordinator.micEnabled {
                            Text(coordinator.currentMicDbText)
                                .font(.caption2.monospacedDigit().weight(.semibold))
                                .foregroundStyle(streaming.active ? Color.cyan : Color.secondary)
                                .padding(.horizontal, 8)
                                .padding(.vertical, 4)
                                .background(Color(.tertiarySystemFill), in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                        }
                    }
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

    private func micSubtitle(streaming: IosStreamingStatus) -> String {
        if !coordinator.micEnabled {
            return "已关闭麦克风采集，开启并在下方启动串流后生效"
        }
        if coordinator.isPausedByInterruption {
            return "通话 / 语音避让暂停中，结束后自动恢复采集"
        }
        if !coordinator.isSessionActive {
            return "已启用 · 点击下方「开始串流」后开始采集并发送"
        }
        if streaming.active {
            return "正在采集 · 48kHz / 5ms RemoteIO 直通电脑混音台"
        }
        return "正在连接目标设备..."
    }

    private var videoCaptureCard: some View {
        let tel = coordinator.videoTelemetry
        let isAudioOnly = coordinator.videoSourceMode == .systemAudioOnly
        return HIGCard {
            VStack(alignment: .leading, spacing: 16) {
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 12) {
                        HStack(spacing: 8) {
                            Image(systemName: coordinator.videoEnabled ? coordinator.videoSourceMode.symbolName : "video.slash")
                                .font(.subheadline.weight(.semibold))
                                .foregroundStyle(coordinator.videoEnabled ? Color.accentColor : Color.secondary)
                            Text("画面与系统音采集")
                                .font(.headline)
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

                    HStack(spacing: 8) {
                        Text(videoCardSubtitle(telemetry: tel))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineSpacing(3)
                            .lineLimit(2)
                        Spacer()
                        if coordinator.videoEnabled && (tel.active || (isAudioOnly && coordinator.isBroadcastReceiving)) {
                            HIGBadgePill(
                                text: isAudioOnly ? "系统音" : (tel.fps > 0 ? "\(tel.fps) fps" : "H.264"),
                                foreground: .green,
                                background: Color.green.opacity(0.15)
                            )
                        }
                    }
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

                                Text(videoCardSecondaryDetail(telemetry: tel))
                                    .font(.caption2.monospacedDigit())
                                    .foregroundStyle(.secondary)
                                    .lineLimit(1)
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
            return "\(coordinator.selectedCameraLens?.name ?? "后置广角") · \(coordinator.videoResolution.label) \(coordinator.videoFps.label)"
        case .screenBroadcast:
            return coordinator.isBroadcastReceiving ? "ReplayKit 屏幕广播推送中" : "ReplayKit 录屏 · 启动串流自动弹窗"
        case .systemAudioOnly:
            return coordinator.isBroadcastReceiving ? "正在采集本机系统声音 (48kHz)" : "仅采集系统声音 · 跳过视频编码"
        }
    }

    private func videoCardSecondaryDetail(telemetry: VideoStreamTelemetry) -> String {
        if coordinator.videoSourceMode == .systemAudioOnly {
            return coordinator.micEnabled
                ? "提示：关闭麦克风后将发送本机 App 系统声音"
                : "通过主音频通道低延迟发送，关闭采集即自动停播"
        }
        if telemetry.active && telemetry.bitrateBps > 0 {
            return "实时码率 \(AudioBitratePreset.formatMeasuredBitrate(telemetry.bitrateBps)) · 已发 \(telemetry.framesSent) 帧"
        }
        return "目标码率 \(coordinator.videoBitrate.label) · UDP \(coordinator.activeVideoPort)"
    }

    private func videoCardSubtitle(telemetry: VideoStreamTelemetry) -> String {
        if !coordinator.videoEnabled {
            return "已关闭采集，支持摄像头、屏幕录制与仅采集系统声音"
        }
        if coordinator.isPausedByInterruption {
            return "通话 / 语音避让暂停中，结束后自动恢复推流"
        }
        if !coordinator.isSessionActive {
            return "已启用（\(coordinator.videoSourceMode.title)）· 点击下方「开始串流」自动启动"
        }
        if coordinator.videoSourceMode == .systemAudioOnly {
            return coordinator.isBroadcastReceiving
                ? "正在推流本机系统声音（.audioApp · 无视频负载）"
                : "等待系统录屏权限确认以开始仅采集系统声音..."
        }
        if coordinator.videoSourceMode == .screenBroadcast && !coordinator.isBroadcastReceiving {
            return "等待系统录屏权限确认以开始屏幕广播..."
        }
        if telemetry.active {
            return "正在推流 · \(telemetry.sourceLabel) · \(telemetry.resolutionLabel)"
        }
        return "正在初始化硬件编码器..."
    }

    private func pcAudioReceiveCard(receiving: IosReceivingStatus) -> some View {
        HIGCard {
            VStack(alignment: .leading, spacing: 16) {
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 12) {
                        HStack(spacing: 8) {
                            Image(systemName: coordinator.isSessionActive && receiving.active ? "speaker.wave.2.fill" : "speaker.wave.2")
                                .font(.subheadline.weight(.semibold))
                                .foregroundStyle(coordinator.isSessionActive && receiving.active ? Color.cyan : Color.secondary)
                            Text("接收电脑音频")
                                .font(.headline)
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

                    HStack(spacing: 8) {
                        Text(receiveSubtitle(receiving: receiving))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineSpacing(3)
                            .lineLimit(2)
                        Spacer()
                        if coordinator.isSessionActive && receiving.active {
                            HIGBadgePill(
                                text: receiving.codec ?? "LIVE",
                                foreground: .cyan,
                                background: Color.cyan.opacity(0.15)
                            )
                        }
                    }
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
                                            pref.title,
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

    private func receiveSubtitle(receiving: IosReceivingStatus) -> String {
        if !coordinator.playbackEnabled {
            return "开启并在下方启动串流后，将电脑音频低延迟播送到本机"
        }
        if coordinator.isPausedByInterruption {
            return "通话 / 语音避让暂停中，结束后自动恢复播放"
        }
        if !coordinator.isSessionActive {
            return "已启用 · 点击下方「开始串流」后开始接收电脑音频"
        }
        if receiving.active {
            let source = receiving.sourceDeviceName ?? "已配对电脑"
            return "正在播放来自 \(source) 的实时音频"
        }
        return "已就绪，请在电脑端将该 iPhone 设为「作为输出」或「双向」"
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

    private var primaryStreamButton: some View {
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
        .padding(.top, 6)
    }
}

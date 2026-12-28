import SwiftUI

/// Tab 4: Settings ("设置") — grouped and ordered by daily priority:
/// 1. Launch & Automation  2. Audio & Transport  3. Power & Reconnect
/// 4. Appearance & Haptics  5. Diagnostics & Telemetry  6. About
struct SettingsTabView: View {
    @ObservedObject var coordinator: AirRelayCoordinator
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @State private var showRenameLocalSheet = false

    var body: some View {
        Group {
            if horizontalSizeClass == .regular {
                HStack(alignment: .top, spacing: 18) {
                    VStack(spacing: 18) {
                        startupAutomationSection
                        audioTransportSection
                        powerProtectionSection
                    }
                    .frame(maxWidth: .infinity)

                    VStack(spacing: 18) {
                        experienceSection
                        diagnosticsSection
                        aboutSection
                    }
                    .frame(maxWidth: .infinity)
                }
            } else {
                VStack(spacing: 18) {
                    startupAutomationSection
                    audioTransportSection
                    powerProtectionSection
                    experienceSection
                    diagnosticsSection
                    aboutSection
                }
            }
        }
        .sheet(isPresented: $showRenameLocalSheet) {
            RenamePromptSheet(
                title: "修改本机名称",
                placeholder: "输入本机显示名称",
                hint: "该名称将用于局域网设备发现与配对展示，留空则恢复系统默认设备名。",
                initialValue: coordinator.localDeviceName
            ) { newName in
                coordinator.updateLocalDeviceName(newName)
            }
        }
    }

    private var startupAutomationSection: some View {
        let paired = coordinator.snapshot?.pairedDevices ?? []
        return VStack(spacing: 8) {
            HIGSectionHeader("启动与自动化")

            HIGCard(padding: 0) {
                VStack(spacing: 0) {
                    HStack(spacing: 12) {
                        Text("启动时自动开始串流")
                            .font(.subheadline.weight(.medium))
                        Spacer()
                        Toggle("", isOn: Binding(
                            get: { coordinator.autoStartStreamingOnLaunch },
                            set: { coordinator.updateAutoStartStreamingOnLaunch($0) }
                        ))
                        .labelsHidden()
                        .tint(.green)
                    }
                    .padding(16)

                    if coordinator.autoStartStreamingOnLaunch {
                        HIGCardDivider().padding(.leading, 16)

                        HStack(spacing: 12) {
                            Text("默认连接设备")
                                .font(.subheadline.weight(.medium))
                            Spacer()
                            Menu {
                                Button {
                                    coordinator.updateAutoStartTargetDevice(nil)
                                } label: {
                                    if coordinator.autoStartTargetDeviceId == nil {
                                        Label("上次使用的设备", systemImage: "checkmark")
                                    } else {
                                        Text("上次使用的设备")
                                    }
                                }

                                if !paired.isEmpty {
                                    Divider()
                                    ForEach(paired) { device in
                                        let labelName = coordinator.displayName(for: device)
                                        Button {
                                            coordinator.updateAutoStartTargetDevice(device.deviceId)
                                        } label: {
                                            if coordinator.autoStartTargetDeviceId == device.deviceId {
                                                Label(labelName, systemImage: "checkmark")
                                            } else {
                                                Text(labelName)
                                            }
                                        }
                                    }
                                }
                            } label: {
                                HStack(spacing: 5) {
                                    Group {
                                        if coordinator.autoStartTargetDeviceId == nil {
                                            Text("上次使用的设备")
                                        } else {
                                            Text(coordinator.autoStartTargetDisplayName)
                                        }
                                    }
                                        .font(.caption.weight(.semibold))
                                        .lineLimit(1)
                                    Image(systemName: "chevron.up.chevron.down")
                                        .font(.system(size: 9, weight: .bold))
                                }
                                .foregroundStyle(Color.accentColor)
                                .padding(.horizontal, 10)
                                .padding(.vertical, 6)
                                .background(Color(.tertiarySystemFill), in: Capsule())
                            }
                        }
                        .padding(.horizontal, 16)
                        .padding(.vertical, 13)

                        HIGCardDivider().padding(.leading, 16)

                        HStack(spacing: 12) {
                            Text("仅恢复上次未停止的串流")
                                .font(.subheadline.weight(.medium))
                            Spacer()
                            Toggle("", isOn: Binding(
                                get: { coordinator.restoreLastSessionStateOnly },
                                set: { coordinator.updateRestoreLastSessionStateOnly($0) }
                            ))
                            .labelsHidden()
                            .tint(.green)
                        }
                        .padding(16)
                    }

                    HIGCardDivider().padding(.leading, 16)

                    HStack(spacing: 12) {
                        Text("来电与语音结束后自动恢复")
                            .font(.subheadline.weight(.medium))
                        Spacer()
                        Toggle("", isOn: Binding(
                            get: { coordinator.autoResumeAfterInterruption },
                            set: { coordinator.updateAutoResumeAfterInterruption($0) }
                        ))
                        .labelsHidden()
                        .tint(.green)
                    }
                    .padding(16)
                }
            }
        }
    }

    private var audioTransportSection: some View {
        VStack(spacing: 8) {
            HIGSectionHeader("音频与传输")

            HIGCard(padding: 0) {
                VStack(spacing: 0) {
                    VStack(alignment: .leading, spacing: 12) {
                        HStack {
                            Text("音频编码质量")
                                .font(.subheadline.weight(.medium))
                            Spacer()
                            Text(LocalizedStringKey(coordinator.selectedBitrate.label))
                                .font(.caption.monospacedDigit().weight(.semibold))
                                .foregroundStyle(coordinator.selectedBitrate.isHiRes24Bit ? Color.orange : Color.accentColor)
                        }

                        Picker("音频编码质量", selection: Binding(
                            get: { coordinator.selectedBitrate.primaryTierSelection },
                            set: { preset in
                                if preset == .losslessPcm && coordinator.selectedBitrate.isHiRes24Bit {
                                    coordinator.updateBitrate(.hiresPcm24)
                                } else {
                                    coordinator.updateBitrate(preset)
                                }
                            }
                        )) {
                            ForEach(AudioBitratePreset.primaryTiers) { preset in
                                Text(LocalizedStringKey(preset.shortLabel)).tag(preset)
                            }
                        }
                        .pickerStyle(.segmented)
                    }
                    .padding(16)

                    HIGCardDivider().padding(.leading, 16)

                    HStack(spacing: 12) {
                        HStack(spacing: 6) {
                            Text("Hi-Res 24-bit 无损母带")
                                .font(.subheadline.weight(.medium))
                            HIGBadgePill(
                                text: "2.30 Mbps",
                                foreground: .orange,
                                background: Color.orange.opacity(0.15)
                            )
                        }
                        Spacer()
                        Toggle("", isOn: Binding(
                            get: { coordinator.selectedBitrate.isHiRes24Bit },
                            set: { coordinator.updateHiRes24BitEnabled($0) }
                        ))
                        .labelsHidden()
                        .tint(.orange)
                    }
                    .padding(16)

                    HIGCardDivider().padding(.leading, 16)

                    VStack(alignment: .leading, spacing: 10) {
                        HStack {
                            Text("语音降噪")
                                .font(.subheadline.weight(.medium))
                            Spacer()
                            Text(coordinator.denoiseLevel.label)
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(coordinator.denoiseLevel == .off ? Color.secondary : Color.accentColor)
                        }

                        Picker("语音降噪", selection: Binding(
                            get: { coordinator.denoiseLevel },
                            set: { coordinator.updateDenoiseLevel($0) }
                        )) {
                            ForEach(DenoiseLevelPreset.allCases) { level in
                                Text(level.label).tag(level)
                            }
                        }
                        .pickerStyle(.segmented)
                    }
                    .padding(16)

                    HIGCardDivider().padding(.leading, 16)

                    HStack(spacing: 12) {
                        Text("局域网加密传输 (QUIC TLS 1.3)")
                            .font(.subheadline.weight(.medium))
                        Spacer()
                        Toggle("", isOn: Binding(
                            get: { coordinator.encryptedTransport },
                            set: { coordinator.updateEncryptedTransport($0) }
                        ))
                        .labelsHidden()
                        .tint(.green)
                    }
                    .padding(16)
                }
            }
        }
    }

    private var diagnosticsSection: some View {
        VStack(spacing: 8) {
            HIGSectionHeader("诊断与遥测")

            HIGCard(padding: 0) {
                VStack(spacing: 0) {
                    NavigationLink {
                        DiagnosticsView(coordinator: coordinator)
                    } label: {
                        HStack(spacing: 12) {
                            ZStack {
                                RoundedRectangle(cornerRadius: 9, style: .continuous)
                                    .fill(Color.cyan.opacity(0.16))
                                Image(systemName: "waveform.path.ecg")
                                    .font(.system(size: 15, weight: .semibold))
                                    .foregroundStyle(.cyan)
                            }
                            .frame(width: 32, height: 32)

                            Text("运行状态与诊断信息")
                                .font(.subheadline.weight(.medium))
                                .foregroundStyle(.primary)

                            Spacer()

                            if let latency = coordinator.effectiveLatencyMs, coordinator.isSessionActive {
                                HIGBadgePill(
                                    text: "\(latency) ms",
                                    foreground: .green,
                                    background: Color.green.opacity(0.15)
                                )
                            }

                            Image(systemName: "chevron.forward")
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(.tertiary)
                        }
                        .padding(.horizontal, 16)
                        .padding(.vertical, 14)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)

                    HIGCardDivider().padding(.leading, 16)

                    HStack(spacing: 12) {
                        Text("记录诊断日志")
                            .font(.subheadline.weight(.medium))
                        Spacer()
                        Toggle("", isOn: Binding(
                            get: { coordinator.diagnosticLoggingEnabled },
                            set: { coordinator.updateDiagnosticLoggingEnabled($0) }
                        ))
                        .labelsHidden()
                        .tint(.green)
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 13)
                }
            }
        }
    }

    private var powerProtectionSection: some View {
        VStack(spacing: 8) {
            HIGSectionHeader("省电与断线保护")

            HIGCard(padding: 0) {
                VStack(spacing: 0) {
                    VStack(alignment: .leading, spacing: 12) {
                        HStack {
                            Text("闲置自动关闭串流")
                                .font(.subheadline.weight(.medium))
                            Spacer()
                            Text(LocalizedStringKey(coordinator.idleAutoStopPreset.label))
                                .font(.caption.monospacedDigit().weight(.semibold))
                                .foregroundStyle(Color.accentColor)
                        }

                        Picker("闲置自动关闭串流", selection: Binding(
                            get: { coordinator.idleAutoStopPreset },
                            set: { coordinator.updateIdleAutoStopPreset($0) }
                        )) {
                            ForEach(IdleAutoStopPreset.allCases) { preset in
                                Text(LocalizedStringKey(preset.shortLabel)).tag(preset)
                            }
                        }
                        .pickerStyle(.segmented)
                    }
                    .padding(16)

                    HIGCardDivider().padding(.leading, 16)

                    VStack(alignment: .leading, spacing: 12) {
                        HStack {
                            Text("非正常断线最大重连次数")
                                .font(.subheadline.weight(.medium))
                            Spacer()
                            Text(LocalizedStringKey(coordinator.maxReconnectAttempts.label))
                                .font(.caption.monospacedDigit().weight(.semibold))
                                .foregroundStyle(Color.accentColor)
                        }

                        Picker("非正常断线最大重连次数", selection: Binding(
                            get: { coordinator.maxReconnectAttempts },
                            set: { coordinator.updateMaxReconnectAttempts($0) }
                        )) {
                            ForEach(MaxReconnectAttemptsPreset.allCases) { preset in
                                Text(LocalizedStringKey(preset.shortLabel)).tag(preset)
                            }
                        }
                        .pickerStyle(.segmented)
                    }
                    .padding(16)
                }
            }
        }
    }

    private var experienceSection: some View {
        VStack(spacing: 8) {
            HIGSectionHeader("外观与交互")

            HIGCard(padding: 0) {
                VStack(spacing: 0) {
                    VStack(alignment: .leading, spacing: 12) {
                        HStack {
                            Text("界面外观")
                                .font(.subheadline.weight(.medium))
                            Spacer()
                            Text(LocalizedStringKey(coordinator.appearanceMode.label))
                                .font(.caption.weight(.medium))
                                .foregroundStyle(.secondary)
                        }

                        Picker("界面外观", selection: Binding(
                            get: { coordinator.appearanceMode },
                            set: { coordinator.updateAppearanceMode($0) }
                        )) {
                            ForEach(AppAppearanceMode.allCases) { mode in
                                Text(LocalizedStringKey(mode.label)).tag(mode)
                            }
                        }
                        .pickerStyle(.segmented)
                    }
                    .padding(16)

                    HIGCardDivider().padding(.leading, 16)

                    HStack(spacing: 12) {
                        Text("操作触觉反馈 (Haptics)")
                            .font(.subheadline.weight(.medium))
                        Spacer()
                        Toggle("", isOn: Binding(
                            get: { coordinator.hapticsEnabled },
                            set: { coordinator.updateHapticsEnabled($0) }
                        ))
                        .labelsHidden()
                        .tint(.green)
                    }
                    .padding(16)
                }
            }
        }
    }

    private var aboutSection: some View {
        let port = coordinator.snapshot?.servicePort ?? 8899
        return VStack(spacing: 8) {
            HIGSectionHeader("关于 AirRelay")

            HIGCard(padding: 0) {
                VStack(spacing: 0) {
                    HStack(spacing: 14) {
                        Image("AirRelayLogo")
                            .resizable()
                            .scaledToFit()
                            .frame(width: 52, height: 52)
                            .clipShape(RoundedRectangle(cornerRadius: 13, style: .continuous))

                        VStack(alignment: .leading, spacing: 3) {
                            Text("AirRelay")
                                .font(.headline)
                            Text(localizedUIFormat("v%@ · 局域网低延迟音视频串流", AppVersionHelper.currentAppVersion))
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }

                        Spacer()
                    }
                    .padding(16)

                    HIGCardDivider().padding(.leading, 16)

                    Button {
                        showRenameLocalSheet = true
                    } label: {
                        HStack(spacing: 8) {
                            Text("本机名称")
                                .font(.subheadline)
                                .foregroundStyle(.primary)
                            Spacer()
                            Text(coordinator.localDeviceName)
                                .font(.caption.monospacedDigit())
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                            Image(systemName: "pencil")
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(Color.accentColor)
                        }
                        .padding(.horizontal, 16)
                        .padding(.vertical, 14)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)

                    HIGCardDivider().padding(.leading, 16)
                    infoRow(title: "配对 / QUIC 端口", value: "\(port)")
                    HIGCardDivider().padding(.leading, 16)
                    infoRow(title: "免加密 UDP 端口", value: "\(port + 1000)")
                    HIGCardDivider().padding(.leading, 16)
                    infoRow(title: "视频 H.264 UDP 端口", value: "\(coordinator.activeVideoPort)")
                    HIGCardDivider().padding(.leading, 16)
                    infoRow(title: "传输引擎核心", value: "Rust Quinn + Mousiki Opus")
                }
            }
        }
    }

    private func infoRow(title: String, value: String) -> some View {
        HStack(spacing: 8) {
            Text(LocalizedStringKey(title))
                .font(.subheadline)
            Spacer()
            Text(value)
                .font(.caption.monospacedDigit())
                .foregroundStyle(.secondary)
                .lineLimit(1)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 14)
    }
}

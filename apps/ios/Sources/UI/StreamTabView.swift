import SwiftUI

/// Tab 1: Stream ("推流") — target summary, high-precision wireless microphone controls, and primary CTA.
struct StreamTabView: View {
    @ObservedObject var coordinator: AirRelayCoordinator

    var body: some View {
        let streaming = coordinator.snapshot?.streaming ?? .empty
        VStack(spacing: 14) {
            targetSummaryCard
            microphoneCard(streaming: streaming)
            pipelineSummaryStrip(streaming: streaming)
            primaryStreamButton(streaming: streaming)
        }
    }

    private var targetSummaryCard: some View {
        Button {
            coordinator.currentTab = .devices
        } label: {
            HIGCard(padding: 14) {
                VStack(alignment: .leading, spacing: 6) {
                    HStack(spacing: 10) {
                        ZStack {
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .fill(Color.accentColor.opacity(0.16))
                            Image(systemName: "desktopcomputer")
                                .font(.system(size: 12, weight: .semibold))
                                .foregroundStyle(Color.accentColor)
                        }
                        .frame(width: 24, height: 24)

                        Text("当前推送目标")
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
                        .padding(.vertical, 4)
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
                        Text("尚未配对接收端电脑，点击前往「设备」页完成配对")
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                            .padding(.leading, 34)
                    }
                }
            }
        }
        .buttonStyle(.plain)
    }

    private func microphoneCard(streaming: IosStreamingStatus) -> some View {
        HIGCard {
            VStack(alignment: .leading, spacing: 14) {
                // Row 1: Title + Enable/Mute Switch; Row 2: Subtitle + Live dBFS Badge
                VStack(alignment: .leading, spacing: 6) {
                    HStack(spacing: 12) {
                        Text("高精度无线麦克风")
                            .font(.headline)
                        Spacer()
                        Toggle("", isOn: Binding(
                            get: { coordinator.micEnabled },
                            set: { coordinator.updateMicEnabled($0) }
                        ))
                        .labelsHidden()
                        .tint(.green)
                    }

                    HStack(spacing: 8) {
                        Text("48kHz / 5ms RemoteIO 直通电脑混音台")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                        Spacer()
                        Text(coordinator.currentMicDbText)
                            .font(.caption2.monospacedDigit().weight(.semibold))
                            .foregroundStyle(streaming.active && coordinator.micEnabled ? .cyan : .secondary)
                            .padding(.horizontal, 7)
                            .padding(.vertical, 3)
                            .background(Color(.tertiarySystemFill), in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                    }
                }

                AudioLevelMeterView(
                    history: coordinator.waveformHistory,
                    levelL: streaming.levelL,
                    levelR: streaming.levelR,
                    isActive: streaming.active && (coordinator.micEnabled || coordinator.testToneEnabled)
                )

                // Live input gain slider (real multiplier inside RemoteIO callback)
                VStack(spacing: 6) {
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

                if streaming.active {
                    HIGCardDivider()
                    Toggle(isOn: Binding(
                        get: { coordinator.testToneEnabled },
                        set: { coordinator.updateTestToneEnabled($0) }
                    )) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("440Hz 纯音调试源")
                                .font(.subheadline.weight(.medium))
                            Text("临时替代麦克风发送纯正弦波，用于快速排查采集与链路问题")
                                .font(.caption2)
                                .foregroundStyle(.secondary)
                        }
                    }
                    .tint(.cyan)
                }
            }
        }
    }

    private func pipelineSummaryStrip(streaming: IosStreamingStatus) -> some View {
        Button {
            coordinator.currentTab = .settings
        } label: {
            HIGCard(padding: 13) {
                HStack(spacing: 10) {
                    HIGBadgePill(
                        text: coordinator.encryptedTransport ? "QUIC 加密" : "局域网 UDP 直连",
                        foreground: coordinator.encryptedTransport ? .blue : .green,
                        background: (coordinator.encryptedTransport ? Color.blue : Color.green).opacity(0.15)
                    )
                    HIGBadgePill(
                        text: coordinator.selectedBitrate.label,
                        foreground: .cyan,
                        background: Color.cyan.opacity(0.15)
                    )
                    Spacer()
                    if streaming.active, let bps = streaming.measuredBitrateBps {
                        Text("\(bps / 1000) kbps")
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

    private func primaryStreamButton(streaming: IosStreamingStatus) -> some View {
        Button {
            coordinator.toggleMainStreaming()
        } label: {
            HStack(spacing: 8) {
                Image(systemName: streaming.active ? "stop.fill" : "play.fill")
                    .font(.subheadline.weight(.bold))
                Text(streaming.active ? "停止音频推流" : "开始音频推流")
                    .font(.body.weight(.semibold))
            }
            .foregroundStyle(.white)
            .frame(maxWidth: .infinity)
            .padding(.vertical, 15)
            .background(
                streaming.active ? Color.red : Color.accentColor,
                in: RoundedRectangle(cornerRadius: 15, style: .continuous)
            )
            .shadow(
                color: (streaming.active ? Color.red : Color.accentColor).opacity(0.28),
                radius: 12,
                x: 0,
                y: 6
            )
        }
        .buttonStyle(.plain)
        .padding(.top, 2)
    }
}

import SwiftUI

/// Tab 4: Settings ("设置") — audio codec, optional LAN QUIC encryption, haptics, appearance, and about.
struct SettingsTabView: View {
    @ObservedObject var coordinator: AirRelayCoordinator

    var body: some View {
        VStack(spacing: 18) {
            audioTransportSection
            experienceSection
            aboutSection
        }
    }

    private var audioTransportSection: some View {
        VStack(spacing: 8) {
            HIGSectionHeader("音频编码与局域网传输")

            HIGCard(padding: 0) {
                VStack(spacing: 0) {
                    VStack(alignment: .leading, spacing: 12) {
                        HStack {
                            Text("音频编码质量")
                                .font(.subheadline.weight(.medium))
                            Spacer()
                            Text(coordinator.selectedBitrate.label)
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
                                Text(preset.shortLabel).tag(preset)
                            }
                        }
                        .pickerStyle(.segmented)
                    }
                    .padding(16)

                    HIGCardDivider().padding(.leading, 16)

                    VStack(alignment: .leading, spacing: 10) {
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
                        Text("48 kHz / 24-bit 无压缩高码率无损 PCM（2.5 ms MTU 分片，与桌面端母带模式完全互通）。")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineSpacing(3)
                    }
                    .padding(16)

                    HIGCardDivider().padding(.leading, 16)

                    VStack(alignment: .leading, spacing: 10) {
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
                        Text("默认关闭以使用免加密低延迟局域网 UDP 秒连；开启后对外串流启用 QUIC TLS 1.3 加密。")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineSpacing(3)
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
                            Text(coordinator.appearanceMode.label)
                                .font(.caption.weight(.medium))
                                .foregroundStyle(.secondary)
                        }

                        Picker("界面外观", selection: Binding(
                            get: { coordinator.appearanceMode },
                            set: { coordinator.updateAppearanceMode($0) }
                        )) {
                            ForEach(AppAppearanceMode.allCases) { mode in
                                Text(mode.label).tag(mode)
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
                    infoRow(title: "本机名称", value: coordinator.snapshot?.localDeviceName ?? "—")
                    HIGCardDivider().padding(.leading, 16)
                    infoRow(title: "配对 / QUIC 端口", value: "\(port)")
                    HIGCardDivider().padding(.leading, 16)
                    infoRow(title: "免加密 UDP 端口", value: "\(port + 1000)")
                    HIGCardDivider().padding(.leading, 16)
                    infoRow(title: "版本", value: "v0.1.0")
                    HIGCardDivider().padding(.leading, 16)
                    infoRow(title: "传输引擎核心", value: "Rust Quinn + Mousiki Opus")
                }
            }
        }
    }

    private func infoRow(title: String, value: String) -> some View {
        HStack(spacing: 8) {
            Text(title)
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

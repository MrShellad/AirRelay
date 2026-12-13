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
                    VStack(alignment: .leading, spacing: 10) {
                        HStack {
                            Text("音频编码质量")
                                .font(.subheadline.weight(.medium))
                            Spacer()
                            Text(coordinator.selectedBitrate.label)
                                .font(.caption.monospacedDigit().weight(.semibold))
                                .foregroundStyle(Color.accentColor)
                        }

                        Picker("音频编码质量", selection: Binding(
                            get: { coordinator.selectedBitrate },
                            set: { coordinator.updateBitrate($0) }
                        )) {
                            ForEach(AudioBitratePreset.allCases) { preset in
                                Text(preset.shortLabel).tag(preset)
                            }
                        }
                        .pickerStyle(.segmented)
                    }
                    .padding(16)

                    HIGCardDivider().padding(.leading, 16)

                    VStack(alignment: .leading, spacing: 5) {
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
                        Text("默认关闭以使用免加密低延迟局域网 UDP 秒连；开启后对外推流启用 QUIC TLS 1.3 加密。")
                            .font(.caption)
                            .foregroundStyle(.secondary)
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
                    VStack(alignment: .leading, spacing: 10) {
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
        .padding(.vertical, 12)
    }
}

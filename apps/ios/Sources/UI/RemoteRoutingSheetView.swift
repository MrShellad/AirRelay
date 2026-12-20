import SwiftUI

/// Bottom drawer sheet opened from the Stream tab header to multi-select
/// remote send targets and receive sources without leaving the Stream view.
struct RemoteRoutingSheetView: View {
    @ObservedObject var coordinator: AirRelayCoordinator
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        let paired = coordinator.snapshot?.pairedDevices ?? []
        let sendCount = coordinator.sendTargetDevices.count
        let receiveCount = coordinator.receiveSourceDevices.count

        NavigationStack {
            ScrollView(.vertical, showsIndicators: false) {
                VStack(spacing: 16) {
                    if paired.isEmpty {
                        emptyPairedCard
                    } else {
                        summaryBar(sendCount: sendCount, receiveCount: receiveCount)
                        deviceSelectionList(paired: paired)
                    }
                }
                .padding(.horizontal, 16)
                .padding(.top, 10)
                .padding(.bottom, 24)
            }
            .background(Color(.systemGroupedBackground).ignoresSafeArea())
            .navigationTitle("输入轨与输出轨")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarLeading) {
                    Button("管理设备") {
                        dismiss()
                        coordinator.currentTab = .devices
                    }
                    .font(.subheadline)
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Button("完成") {
                        dismiss()
                    }
                    .fontWeight(.semibold)
                }
            }
        }
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
    }

    private func summaryBar(sendCount: Int, receiveCount: Int) -> some View {
        HIGCard(padding: 14) {
            HStack(spacing: 10) {
                HIGBadgePill(
                    text: localizedUIFormat("输入轨 %d 台", sendCount),
                    foreground: sendCount > 0 ? Color.accentColor : Color.secondary,
                    background: (sendCount > 0 ? Color.accentColor : Color.secondary).opacity(0.15)
                )
                HIGBadgePill(
                    text: localizedUIFormat("输出轨 %d 台", receiveCount),
                    foreground: receiveCount > 0 ? Color.cyan : Color.secondary,
                    background: (receiveCount > 0 ? Color.cyan : Color.secondary).opacity(0.15)
                )
                Spacer()
                Text("支持多选")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
        }
    }

    private func deviceSelectionList(paired: [IosPairedDevice]) -> some View {
        HIGCard(padding: 0) {
            VStack(spacing: 0) {
                ForEach(Array(paired.enumerated()), id: \.element.id) { index, device in
                    let isSend = coordinator.isSendTargetEnabled(device.deviceId)
                    let isReceive = coordinator.isReceiveSourceEnabled(device.deviceId)

                    VStack(alignment: .leading, spacing: 12) {
                        HStack(alignment: .center, spacing: 12) {
                            DeviceKindIconView(
                                kind: device.resolvedDeviceKind,
                                boxSize: 52,
                                iconSize: 24,
                                cornerRadius: 12,
                                foreground: (isSend || isReceive) ? Color.accentColor : Color.secondary,
                                background: (isSend || isReceive) ? Color.accentColor.opacity(0.16) : Color(.tertiarySystemFill)
                            )

                            VStack(alignment: .leading, spacing: 4) {
                                HStack(spacing: 6) {
                                    Circle()
                                        .fill(device.online ? Color.green : Color.secondary.opacity(0.45))
                                        .frame(width: 7, height: 7)
                                    Text(coordinator.displayName(for: device))
                                        .font(.subheadline.weight(.semibold))
                                        .foregroundStyle(.primary)
                                        .lineLimit(1)
                                }

                                HStack(spacing: 5) {
                                    Text(localizedUIString(device.resolvedDeviceKind.displayLabel))
                                        .font(.caption2.weight(.medium))
                                        .foregroundStyle(.secondary)
                                    if let versionText = device.displayVersionText {
                                        Text(versionText)
                                            .font(.caption2.monospacedDigit().weight(device.isVersionOutdated ? .semibold : .medium))
                                            .foregroundStyle(device.isVersionOutdated ? Color.red : Color.secondary)
                                    }
                                }
                                .lineLimit(1)

                                Text("\(device.address) · \(device.transportBadge)")
                                    .environment(\.layoutDirection, .leftToRight)
                                    .font(.caption2.monospacedDigit())
                                    .foregroundStyle(.secondary)
                                    .lineLimit(1)
                            }

                            Spacer(minLength: 4)
                        }

                        HStack(spacing: 10) {
                            directionChip(
                                title: "输入轨",
                                icon: isSend ? "mic.circle.fill" : "mic.circle",
                                selected: isSend,
                                accent: Color.accentColor
                            ) {
                                coordinator.setSendTargetEnabled(device.deviceId, enabled: !isSend)
                            }

                            directionChip(
                                title: "输出轨",
                                icon: isReceive ? "speaker.wave.2.circle.fill" : "speaker.wave.2.circle",
                                selected: isReceive,
                                accent: Color.cyan
                            ) {
                                coordinator.setReceiveSourceEnabled(device.deviceId, enabled: !isReceive)
                            }
                        }
                        .padding(.leading, 64)
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 14)

                    if index < paired.count - 1 {
                        HIGCardDivider().padding(.leading, 16)
                    }
                }
            }
        }
    }

    private func directionChip(
        title: String,
        icon: String,
        selected: Bool,
        accent: Color,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            HStack(spacing: 6) {
                Image(systemName: icon)
                    .font(.subheadline.weight(.semibold))
                Text(LocalizedStringKey(title))
                    .font(.caption.weight(.semibold))
            }
            .foregroundStyle(selected ? accent : Color.secondary)
            .frame(maxWidth: .infinity)
            .padding(.vertical, 9)
            .background(
                selected ? accent.opacity(0.16) : Color(.tertiarySystemFill),
                in: RoundedRectangle(cornerRadius: 10, style: .continuous)
            )
        }
        .buttonStyle(.plain)
    }

    private var emptyPairedCard: some View {
        HIGCard(padding: 20) {
            VStack(spacing: 14) {
                Image(systemName: "desktopcomputer.trianglebadge.exclamationmark")
                    .font(.title2)
                    .foregroundStyle(.secondary)
                Text("尚未配对远端设备")
                    .font(.subheadline.weight(.semibold))
                Button {
                    dismiss()
                    coordinator.currentTab = .devices
                } label: {
                    Text("前往「设备」页配对")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(.white)
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 12)
                        .background(Color.accentColor, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                }
                .buttonStyle(.plain)
            }
        }
    }
}

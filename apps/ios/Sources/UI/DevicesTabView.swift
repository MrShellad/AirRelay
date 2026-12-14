import SwiftUI

/// Tab 3: Devices ("设备") — remote service management only (paired remote services,
/// per-service routing enablement for future multi-service support, Bonjour discovery, manual pairing).
/// Local streaming behaviors (start/stop session, mic, video, PC playback) live strictly in StreamTabView.
struct DevicesTabView: View {
    @ObservedObject var coordinator: AirRelayCoordinator
    @State private var showManualForm = false
    @State private var manualHost = ""
    @State private var manualPort = "8899"

    var body: some View {
        let paired = coordinator.snapshot?.pairedDevices ?? []
        let unpaired = (coordinator.snapshot?.discoveredPeers ?? []).filter { !$0.isPaired }

        VStack(spacing: 18) {
            pairedServicesSection(paired: paired)
            discoveredListSection(unpaired: unpaired)
            manualPairingSection
        }
    }

    private func pairedServicesSection(paired: [IosPairedDevice]) -> some View {
        let enabledCount = coordinator.enabledRemoteServices.count
        return VStack(spacing: 8) {
            HIGSectionHeader("已配对远端服务") {
                if !paired.isEmpty {
                    HIGBadgePill(
                        text: "已启用 \(enabledCount)/\(paired.count)",
                        foreground: enabledCount > 0 ? Color.accentColor : Color.secondary,
                        background: (enabledCount > 0 ? Color.accentColor : Color.secondary).opacity(0.15)
                    )
                }
            }

            HIGCard(padding: 0) {
                if paired.isEmpty {
                    Text("暂无已配对远端服务。请在下方局域网列表中点击设备，或展开手动输入 IP 与端口完成 6 位数字配对。")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .padding(16)
                } else {
                    VStack(spacing: 0) {
                        ForEach(Array(paired.enumerated()), id: \.element.id) { index, device in
                            let isEnabled = coordinator.isRemoteServiceEnabled(device.deviceId)
                            let isPrimary = coordinator.selectedTargetDevice?.deviceId == device.deviceId

                            VStack(alignment: .leading, spacing: 12) {
                                HStack(spacing: 10) {
                                    DeviceKindIconView(
                                        kind: device.resolvedDeviceKind,
                                        boxSize: 34,
                                        iconSize: 17,
                                        cornerRadius: 9,
                                        foreground: isEnabled ? Color.accentColor : Color.secondary,
                                        background: isEnabled ? Color.accentColor.opacity(0.16) : Color(.tertiarySystemFill)
                                    )

                                    VStack(alignment: .leading, spacing: 3) {
                                        HStack(spacing: 6) {
                                            Circle()
                                                .fill(device.online ? Color.green : Color.secondary.opacity(0.45))
                                                .frame(width: 7, height: 7)
                                            Text(device.displayName)
                                                .font(.subheadline.weight(.semibold))
                                                .foregroundStyle(.primary)
                                                .lineLimit(1)
                                        }

                                        Text("\(device.resolvedDeviceKind.displayLabel) · \(device.address) · \(device.transportBadge)")
                                            .font(.caption2.monospacedDigit())
                                            .foregroundStyle(.secondary)
                                            .lineLimit(1)
                                    }

                                    Spacer(minLength: 8)

                                    Toggle("", isOn: Binding(
                                        get: { isEnabled },
                                        set: { coordinator.setRemoteServiceEnabled(device.deviceId, enabled: $0) }
                                    ))
                                    .labelsHidden()
                                    .tint(.green)
                                }

                                HStack(spacing: 8) {
                                    if isPrimary {
                                        HIGBadgePill(
                                            text: "主远端服务",
                                            foreground: Color.accentColor,
                                            background: Color.accentColor.opacity(0.15)
                                        )
                                    } else if isEnabled {
                                        Button("设为主服务") {
                                            coordinator.selectTargetDevice(device.deviceId)
                                        }
                                        .font(.caption.weight(.semibold))
                                        .foregroundStyle(Color.accentColor)
                                        .padding(.horizontal, 10)
                                        .padding(.vertical, 5)
                                        .background(Color.accentColor.opacity(0.14), in: Capsule())
                                    } else {
                                        HIGBadgePill(
                                            text: "未启用",
                                            foreground: .secondary,
                                            background: Color(.tertiarySystemFill)
                                        )
                                    }

                                    Spacer()

                                    Button("取消配对") {
                                        coordinator.revokePairing(deviceId: device.deviceId)
                                    }
                                    .font(.caption.weight(.semibold))
                                    .foregroundStyle(.red)
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 5)
                                    .background(Color.red.opacity(0.14), in: Capsule())
                                }
                                .padding(.leading, 44)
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
        }
    }

    private func discoveredListSection(unpaired: [IosDiscoveredPeer]) -> some View {
        VStack(spacing: 8) {
            HIGSectionHeader("局域网发现列表 (Bonjour)") {
                Button {
                    coordinator.refreshDiscovery()
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "arrow.clockwise")
                            .font(.caption.weight(.semibold))
                            .rotationEffect(.degrees(coordinator.isRefreshingDiscovery ? 360 : 0))
                            .animation(
                                coordinator.isRefreshingDiscovery ? .linear(duration: 0.6) : .default,
                                value: coordinator.isRefreshingDiscovery
                            )
                        Text("刷新扫描")
                            .font(.caption.weight(.medium))
                    }
                    .foregroundStyle(Color.accentColor)
                }
            }

            HIGCard(padding: 0) {
                if unpaired.isEmpty {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("正在扫描同一局域网内运行 AirRelay 的电脑...")
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                        Text("若路由器禁用组播，请使用下方“手动输入 IP 与端口”发起配对。")
                            .font(.caption)
                            .foregroundStyle(.tertiary)
                    }
                    .padding(16)
                } else {
                    VStack(spacing: 0) {
                        ForEach(Array(unpaired.enumerated()), id: \.element.id) { index, peer in
                            VStack(alignment: .leading, spacing: 8) {
                                HStack(spacing: 10) {
                                    DeviceKindIconView(
                                        kind: peer.resolvedDeviceKind,
                                        boxSize: 32,
                                        iconSize: 16,
                                        cornerRadius: 9,
                                        foreground: Color.secondary,
                                        background: Color(.tertiarySystemFill)
                                    )

                                    Text(peer.deviceName)
                                        .font(.subheadline.weight(.semibold))
                                        .lineLimit(1)

                                    Spacer()

                                    if peer.compatible {
                                        Button("配对") {
                                            coordinator.beginPairing(deviceId: peer.deviceId)
                                        }
                                        .font(.caption.weight(.semibold))
                                        .foregroundStyle(.white)
                                        .padding(.horizontal, 12)
                                        .padding(.vertical, 7)
                                        .background(Color.accentColor, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                                    } else {
                                        HIGBadgePill(
                                            text: "版本不兼容",
                                            foreground: .red,
                                            background: Color.red.opacity(0.15)
                                        )
                                    }
                                }

                                Text("\(peer.resolvedDeviceKind.displayLabel) · \(peer.address) · \(peer.transportBadge) · v\(peer.protocolVersion)")
                                    .font(.caption2.monospacedDigit())
                                    .foregroundStyle(.secondary)
                                    .padding(.leading, 42)
                            }
                            .padding(.horizontal, 16)
                            .padding(.vertical, 14)

                            if index < unpaired.count - 1 {
                                HIGCardDivider().padding(.leading, 16)
                            }
                        }
                    }
                }
            }
        }
    }

    private var manualPairingSection: some View {
        VStack(spacing: 8) {
            HIGSectionHeader("手动配对")

            HIGCard(padding: 0) {
                VStack(spacing: 0) {
                    Button {
                        withAnimation(.easeInOut(duration: 0.2)) {
                            showManualForm.toggle()
                        }
                    } label: {
                        HStack(spacing: 12) {
                            ZStack {
                                RoundedRectangle(cornerRadius: 9, style: .continuous)
                                    .fill(Color.indigo.opacity(0.16))
                                Image(systemName: "plus")
                                    .font(.system(size: 14, weight: .semibold))
                                    .foregroundStyle(.indigo)
                            }
                            .frame(width: 32, height: 32)

                            Text("手动输入 IP 与端口")
                                .font(.subheadline.weight(.medium))
                                .foregroundStyle(.primary)

                            Spacer()

                            Image(systemName: "chevron.down")
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(.secondary)
                                .rotationEffect(.degrees(showManualForm ? 180 : 0))
                        }
                        .padding(.horizontal, 16)
                        .padding(.vertical, 12)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)

                    if showManualForm {
                        HIGCardDivider()
                        VStack(spacing: 14) {
                            HStack(spacing: 8) {
                                TextField("电脑局域网 IP（如 192.168.1.10）", text: $manualHost)
                                    .keyboardType(.decimalPad)
                                    .textInputAutocapitalization(.never)
                                    .autocorrectionDisabled(true)
                                    .font(.footnote.monospacedDigit())
                                    .padding(.horizontal, 12)
                                    .padding(.vertical, 11)
                                    .background(Color(.tertiarySystemFill), in: RoundedRectangle(cornerRadius: 10, style: .continuous))

                                TextField("8899", text: $manualPort)
                                    .keyboardType(.numberPad)
                                    .font(.footnote.monospacedDigit())
                                    .frame(width: 76)
                                    .padding(.horizontal, 12)
                                    .padding(.vertical, 11)
                                    .background(Color(.tertiarySystemFill), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                            }

                            Button {
                                let host = manualHost.trimmingCharacters(in: .whitespacesAndNewlines)
                                let port = manualPort.trimmingCharacters(in: .whitespacesAndNewlines)
                                let targetAddress = host.contains(":") || port.isEmpty ? host : "\(host):\(port)"
                                coordinator.beginManualPairing(address: targetAddress)
                            } label: {
                                Text("发起 6 位验证码配对")
                                    .font(.subheadline.weight(.semibold))
                                    .foregroundStyle(.white)
                                    .frame(maxWidth: .infinity)
                                    .padding(.vertical, 12)
                                    .background(Color.accentColor, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                            }
                            .disabled(manualHost.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                            .opacity(manualHost.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? 0.45 : 1.0)
                        }
                        .padding(16)
                    }
                }
            }
        }
    }
}

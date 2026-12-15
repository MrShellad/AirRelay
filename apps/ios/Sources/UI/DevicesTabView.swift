import SwiftUI

/// Tab 3: Devices ("设备") — remote service management only (paired remote services,
/// per-service routing enablement for future multi-service support, Bonjour discovery, manual pairing).
/// Local streaming behaviors (start/stop session, mic, video, PC playback) live strictly in StreamTabView.
struct DevicesTabView: View {
    @ObservedObject var coordinator: AirRelayCoordinator
    @State private var showManualForm = false
    @State private var showQrScanner = false
    @State private var manualHost = ""
    @State private var manualPort = "8899"
    @State private var openSwipeDeviceId: String?
    @State private var renamingDevice: IosPairedDevice?
    @State private var renameDraft = ""
    @State private var deletingDevice: IosPairedDevice?

    var body: some View {
        let paired = coordinator.snapshot?.pairedDevices ?? []
        let unpaired = (coordinator.snapshot?.discoveredPeers ?? []).filter { !$0.isPaired }

        VStack(spacing: 18) {
            pairedServicesSection(paired: paired)
            discoveredListSection(unpaired: unpaired)
            pairingToolsSection
        }
        .sheet(isPresented: $showQrScanner) {
            QrCodeScannerSheet(
                onScanned: { code in
                    coordinator.beginQrPairing(rawPayload: code)
                },
                onOpenSettings: {
                    coordinator.openSystemSettings()
                }
            )
        }
        .alert(
            "修改设备名称",
            isPresented: Binding(
                get: { renamingDevice != nil },
                set: { if !$0 { renamingDevice = nil } }
            )
        ) {
            TextField("输入设备备注名称", text: $renameDraft)
                .autocorrectionDisabled(true)
            Button("取消", role: .cancel) {
                renamingDevice = nil
            }
            Button("保存") {
                if let target = renamingDevice {
                    coordinator.renameRemoteDevice(deviceId: target.deviceId, newName: renameDraft)
                }
                renamingDevice = nil
            }
        } message: {
            Text("留空保存将恢复远端设备原始名称。")
        }
        .alert(
            "确认删除配对？",
            isPresented: Binding(
                get: { deletingDevice != nil },
                set: { if !$0 { deletingDevice = nil } }
            )
        ) {
            Button("取消", role: .cancel) {
                deletingDevice = nil
            }
            Button("删除配对", role: .destructive) {
                if let target = deletingDevice {
                    coordinator.revokePairing(deviceId: target.deviceId)
                }
                deletingDevice = nil
            }
        } message: {
            if let target = deletingDevice {
                Text(localizedUIFormat("删除后将断开与「%@」的配对关系，再次连接需重新验证 6 位配对码。", coordinator.displayName(for: target)))
            }
        }
    }

    private func pairedServicesSection(paired: [IosPairedDevice]) -> some View {
        let enabledCount = coordinator.enabledRemoteServices.count
        return VStack(spacing: 8) {
            HIGSectionHeader("已配对远端服务") {
                if !paired.isEmpty {
                    HIGBadgePill(
                        text: localizedUIFormat("已启用 %d/%d", enabledCount, paired.count),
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
                            let isInputTrack = coordinator.isSendTargetEnabled(device.deviceId)
                            let isOutputTrack = coordinator.isReceiveSourceEnabled(device.deviceId)
                            let displayTitle = coordinator.displayName(for: device)

                            PairedDeviceSwipeRow(
                                deviceId: device.deviceId,
                                openSwipeDeviceId: $openSwipeDeviceId,
                                onRename: {
                                    renameDraft = displayTitle
                                    renamingDevice = device
                                },
                                onDelete: {
                                    deletingDevice = device
                                }
                            ) {
                                VStack(alignment: .leading, spacing: 12) {
                                    HStack(alignment: .center, spacing: 12) {
                                        DeviceKindIconView(
                                            kind: device.resolvedDeviceKind,
                                            boxSize: 52,
                                            iconSize: 24,
                                            cornerRadius: 12,
                                            foreground: isEnabled ? Color.accentColor : Color.secondary,
                                            background: isEnabled ? Color.accentColor.opacity(0.16) : Color(.tertiarySystemFill)
                                        )

                                        VStack(alignment: .leading, spacing: 4) {
                                            HStack(spacing: 6) {
                                                Circle()
                                                    .fill(device.online ? Color.green : Color.secondary.opacity(0.45))
                                                    .frame(width: 7, height: 7)
                                                Text(displayTitle)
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
                                        if isInputTrack {
                                            HIGBadgePill(
                                                text: "输入轨",
                                                foreground: Color.accentColor,
                                                background: Color.accentColor.opacity(0.15)
                                            )
                                        }
                                        if isOutputTrack {
                                            HIGBadgePill(
                                                text: "输出轨",
                                                foreground: Color.cyan,
                                                background: Color.cyan.opacity(0.15)
                                            )
                                        }
                                        if !isInputTrack && !isOutputTrack {
                                            HIGBadgePill(
                                                text: "未启用",
                                                foreground: .secondary,
                                                background: Color(.tertiarySystemFill)
                                            )
                                        }

                                        Spacer()
                                    }
                                    .padding(.leading, 64)
                                }
                                .padding(.horizontal, 16)
                                .padding(.vertical, 14)
                                .background(Color(.secondarySystemGroupedBackground))
                            }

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
                            HStack(alignment: .center, spacing: 12) {
                                DeviceKindIconView(
                                    kind: peer.resolvedDeviceKind,
                                    boxSize: 52,
                                    iconSize: 24,
                                    cornerRadius: 12,
                                    foreground: Color.secondary,
                                    background: Color(.tertiarySystemFill)
                                )

                                VStack(alignment: .leading, spacing: 4) {
                                    Text(peer.deviceName)
                                        .font(.subheadline.weight(.semibold))
                                        .lineLimit(1)

                                    HStack(spacing: 5) {
                                        Text(localizedUIString(peer.resolvedDeviceKind.displayLabel))
                                            .font(.caption2.weight(.medium))
                                            .foregroundStyle(.secondary)
                                        if let versionText = peer.displayVersionText {
                                            Text(versionText)
                                                .font(.caption2.monospacedDigit().weight(peer.isVersionOutdated ? .semibold : .medium))
                                                .foregroundStyle(peer.isVersionOutdated ? Color.red : Color.secondary)
                                        }
                                    }
                                    .lineLimit(1)

                                    Text("\(peer.address) · \(peer.transportBadge)")
                                        .font(.caption2.monospacedDigit())
                                        .foregroundStyle(.secondary)
                                        .lineLimit(1)
                                }

                                Spacer(minLength: 8)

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

    private var pairingToolsSection: some View {
        VStack(spacing: 8) {
            HIGSectionHeader("添加与配对")

            HIGCard(padding: 0) {
                VStack(spacing: 0) {
                    Button {
                        showQrScanner = true
                    } label: {
                        HStack(spacing: 12) {
                            ZStack {
                                RoundedRectangle(cornerRadius: 9, style: .continuous)
                                    .fill(Color.accentColor.opacity(0.16))
                                Image(systemName: "qrcode.viewfinder")
                                    .font(.system(size: 15, weight: .semibold))
                                    .foregroundStyle(Color.accentColor)
                            }
                            .frame(width: 32, height: 32)

                            Text("扫码配对")
                                .font(.subheadline.weight(.medium))
                                .foregroundStyle(.primary)

                            Spacer()

                            Image(systemName: "chevron.right")
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(.tertiary)
                        }
                        .padding(.horizontal, 16)
                        .padding(.vertical, 13)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)

                    HIGCardDivider().padding(.leading, 16)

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
                        .padding(.vertical, 13)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)

                    if showManualForm {
                        HIGCardDivider().padding(.leading, 16)

                        LabeledContent("IP 地址") {
                            TextField("如 192.168.1.10", text: $manualHost)
                                .keyboardType(.decimalPad)
                                .textInputAutocapitalization(.never)
                                .autocorrectionDisabled(true)
                                .multilineTextAlignment(.trailing)
                                .font(.subheadline.monospacedDigit())
                        }
                        .font(.subheadline)
                        .frame(minHeight: 44)
                        .padding(.horizontal, 16)

                        HIGCardDivider().padding(.leading, 16)

                        LabeledContent("端口") {
                            TextField("8899", text: $manualPort)
                                .keyboardType(.numberPad)
                                .multilineTextAlignment(.trailing)
                                .font(.subheadline.monospacedDigit())
                        }
                        .font(.subheadline)
                        .frame(minHeight: 44)
                        .padding(.horizontal, 16)

                        HIGCardDivider().padding(.leading, 16)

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
                        .padding(16)
                    }
                }
            }
        }
    }
}

/// Native-feeling left/right swipe action row for paired remote devices inside a ScrollView:
/// - Leading swipe (swipe right): Rename device (blue)
/// - Trailing swipe (swipe left): Rename (blue) + Delete pairing (red, far-right per iOS HIG)
private struct PairedDeviceSwipeRow<Content: View>: View {
    let deviceId: String
    @Binding var openSwipeDeviceId: String?
    let onRename: () -> Void
    let onDelete: () -> Void
    @ViewBuilder let content: () -> Content

    private let actionWidth: CGFloat = 78
    private var trailingWidth: CGFloat { actionWidth * 2 }

    @State private var offset: CGFloat = 0
    @State private var dragStartOffset: CGFloat?
    @State private var isHorizontalDrag = false

    var body: some View {
        ZStack {
            // Leading action (swipe right): Rename
            HStack(spacing: 0) {
                swipeActionButton(
                    title: "改名",
                    systemImage: "pencil",
                    background: Color.accentColor
                ) {
                    close()
                    onRename()
                }
                .frame(width: actionWidth)
                Spacer(minLength: 0)
            }
            .opacity(offset > 2 ? 1 : 0)

            // Trailing actions (swipe left): Rename + Delete (destructive on far right)
            HStack(spacing: 0) {
                Spacer(minLength: 0)
                swipeActionButton(
                    title: "改名",
                    systemImage: "pencil",
                    background: Color.accentColor
                ) {
                    close()
                    onRename()
                }
                .frame(width: actionWidth)

                swipeActionButton(
                    title: "删除",
                    systemImage: "trash.fill",
                    background: Color.red
                ) {
                    close()
                    onDelete()
                }
                .frame(width: actionWidth)
            }
            .opacity(offset < -2 ? 1 : 0)

            content()
                .offset(x: offset)
                .contentShape(Rectangle())
                .onTapGesture {
                    if abs(offset) > 1 {
                        close()
                    }
                }
                .simultaneousGesture(
                    DragGesture(minimumDistance: 16, coordinateSpace: .local)
                        .onChanged { value in
                            let dx = value.translation.width
                            let dy = value.translation.height
                            if dragStartOffset == nil {
                                // Only claim the gesture when clearly horizontal so vertical ScrollView stays smooth.
                                guard abs(dx) > abs(dy) * 1.35 else { return }
                                dragStartOffset = offset
                                isHorizontalDrag = true
                            }
                            guard isHorizontalDrag, let start = dragStartOffset else { return }
                            let proposed = start + dx
                            offset = max(-trailingWidth - 16, min(actionWidth + 16, proposed))
                        }
                        .onEnded { value in
                            defer {
                                dragStartOffset = nil
                                isHorizontalDrag = false
                            }
                            guard isHorizontalDrag else { return }
                            let predicted = offset + value.predictedEndTranslation.width * 0.2
                            withAnimation(.spring(response: 0.28, dampingFraction: 0.84)) {
                                if predicted > actionWidth * 0.45 {
                                    offset = actionWidth
                                    openSwipeDeviceId = deviceId
                                } else if predicted < -trailingWidth * 0.35 {
                                    offset = -trailingWidth
                                    openSwipeDeviceId = deviceId
                                } else {
                                    offset = 0
                                    if openSwipeDeviceId == deviceId {
                                        openSwipeDeviceId = nil
                                    }
                                }
                            }
                        }
                )
        }
        .clipped()
        .onChange(of: openSwipeDeviceId) { currentOpen in
            if currentOpen != deviceId && abs(offset) > 0.5 {
                withAnimation(.spring(response: 0.26, dampingFraction: 0.86)) {
                    offset = 0
                }
            }
        }
    }

    private func close() {
        withAnimation(.spring(response: 0.26, dampingFraction: 0.86)) {
            offset = 0
            if openSwipeDeviceId == deviceId {
                openSwipeDeviceId = nil
            }
        }
    }

    private func swipeActionButton(
        title: String,
        systemImage: String,
        background: Color,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            VStack(spacing: 4) {
                Image(systemName: systemImage)
                    .font(.system(size: 16, weight: .semibold))
                Text(LocalizedStringKey(title))
                    .font(.caption2.weight(.semibold))
            }
            .foregroundStyle(.white)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(background)
        }
        .buttonStyle(.plain)
    }
}

import SwiftUI
#if canImport(UIKit)
import UIKit
#endif

private struct PendingUndoDelete: Equatable {
    let device: IosPairedDevice
    let displayName: String
    var remainingSeconds: Int
}

private enum DevicesActiveSheet: Identifiable {
    case qrScanner
    case rename(IosPairedDevice)

    var id: String {
        switch self {
        case .qrScanner:
            return "qrScanner"
        case .rename(let device):
            return "rename-\(device.deviceId)"
        }
    }
}

/// Tab 3: Devices ("设备") — remote service management only (paired remote services,
/// per-service routing enablement for future multi-service support, Bonjour discovery, manual pairing).
/// Local streaming behaviors (start/stop session, mic, video, PC playback) live strictly in StreamTabView.
struct DevicesTabView: View {
    @ObservedObject var coordinator: AirRelayCoordinator
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.layoutDirection) private var layoutDirection
    @State private var showManualForm = false
    @State private var activeSheet: DevicesActiveSheet?
    @State private var manualHost = ""
    @State private var manualPort = "8899"
    @State private var openSwipeDeviceId: String?
    @State private var pendingUndoDelete: PendingUndoDelete?
    @State private var pendingDeleteTask: Task<Void, Never>?

    var body: some View {
        let allPaired = coordinator.snapshot?.pairedDevices ?? []
        let paired = allPaired.filter { $0.deviceId != pendingUndoDelete?.device.deviceId }
        let unpaired = (coordinator.snapshot?.discoveredPeers ?? []).filter { !$0.isPaired }

        VStack(spacing: 18) {
            if let pending = pendingUndoDelete {
                undoDeleteBanner(pending)
                    .transition(.move(edge: .top).combined(with: .opacity))
            }

            if horizontalSizeClass == .regular {
                HStack(alignment: .top, spacing: 18) {
                    pairedServicesSection(paired: paired)
                        .frame(maxWidth: .infinity)

                    VStack(spacing: 18) {
                        discoveredListSection(unpaired: unpaired)
                        pairingToolsSection
                    }
                    .frame(maxWidth: .infinity)
                }
            } else {
                pairedServicesSection(paired: paired)
                discoveredListSection(unpaired: unpaired)
                pairingToolsSection
            }
        }
        .animation(.spring(response: 0.28, dampingFraction: 0.84), value: pendingUndoDelete)
        .onDisappear {
            commitPendingDeleteIfNeeded()
        }
        .sheet(item: $activeSheet) { sheet in
            switch sheet {
            case .qrScanner:
                QrCodeScannerSheet(
                    onScanned: { code in
                        coordinator.beginQrPairing(rawPayload: code)
                    },
                    onOpenSettings: {
                        coordinator.openSystemSettings()
                    }
                )
            case .rename(let device):
                RenamePromptSheet(
                    title: "修改设备名称",
                    placeholder: "输入设备备注名称",
                    hint: "留空保存将恢复远端设备原始名称。",
                    initialValue: coordinator.displayName(for: device)
                ) { newName in
                    coordinator.renameRemoteDevice(deviceId: device.deviceId, newName: newName)
                }
            }
        }
    }

    private func undoDeleteBanner(_ pending: PendingUndoDelete) -> some View {
        HIGCard(padding: 14) {
            HStack(spacing: 12) {
                ZStack {
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .fill(Color.red.opacity(0.16))
                    Image(systemName: "trash.fill")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(.red)
                }
                .frame(width: 28, height: 28)

                VStack(alignment: .leading, spacing: 2) {
                    Text(localizedUIFormat("已删除「%@」", pending.displayName))
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(.primary)
                        .lineLimit(1)
                    Text(localizedUIFormat("%d 秒后彻底断开配对", pending.remainingSeconds))
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(.secondary)
                }

                Spacer(minLength: 6)

                Button {
                    cancelPendingDelete()
                } label: {
                    Text("撤销")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(.white)
                        .padding(.horizontal, 14)
                        .padding(.vertical, 7)
                        .background(Color.accentColor, in: Capsule())
                }
                .buttonStyle(.plain)
            }
        }
    }

    private func scheduleUndoDelete(for device: IosPairedDevice, displayName: String) {
        commitPendingDeleteIfNeeded()
        openSwipeDeviceId = nil
        let countdownSeconds = 4
        withAnimation(.spring(response: 0.28, dampingFraction: 0.84)) {
            pendingUndoDelete = PendingUndoDelete(
                device: device,
                displayName: displayName,
                remainingSeconds: countdownSeconds
            )
        }
        pendingDeleteTask = Task { @MainActor in
            for remaining in stride(from: countdownSeconds - 1, through: 0, by: -1) {
                try? await Task.sleep(nanoseconds: 1_000_000_000)
                if Task.isCancelled { return }
                if remaining == 0 {
                    commitPendingDeleteIfNeeded()
                } else if var current = pendingUndoDelete,
                          current.device.deviceId == device.deviceId {
                    current.remainingSeconds = remaining
                    pendingUndoDelete = current
                }
            }
        }
    }

    private func cancelPendingDelete() {
        pendingDeleteTask?.cancel()
        pendingDeleteTask = nil
        withAnimation(.spring(response: 0.28, dampingFraction: 0.84)) {
            pendingUndoDelete = nil
        }
    }

    private func commitPendingDeleteIfNeeded() {
        pendingDeleteTask?.cancel()
        pendingDeleteTask = nil
        guard let pending = pendingUndoDelete else { return }
        pendingUndoDelete = nil
        coordinator.revokePairing(deviceId: pending.device.deviceId)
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
                                hapticsEnabled: coordinator.hapticsEnabled,
                                openSwipeDeviceId: $openSwipeDeviceId,
                                onRename: {
                                    activeSheet = .rename(device)
                                },
                                onDelete: {
                                    scheduleUndoDelete(for: device, displayName: displayTitle)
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
                                                .environment(\.layoutDirection, .leftToRight)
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
                                        .environment(\.layoutDirection, .leftToRight)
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
                        activeSheet = .qrScanner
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

                            Image(systemName: "chevron.forward")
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
                                .multilineTextAlignment(layoutDirection == .rightToLeft ? .leading : .trailing)
                                .environment(\.layoutDirection, .leftToRight)
                                .font(.subheadline.monospacedDigit())
                        }
                        .font(.subheadline)
                        .frame(minHeight: 44)
                        .padding(.horizontal, 16)

                        HIGCardDivider().padding(.leading, 16)

                        LabeledContent("端口") {
                            TextField("8899", text: $manualPort)
                                .keyboardType(.numberPad)
                                .multilineTextAlignment(layoutDirection == .rightToLeft ? .leading : .trailing)
                                .environment(\.layoutDirection, .leftToRight)
                                .font(.subheadline.monospacedDigit())
                        }
                        .font(.subheadline)
                        .frame(minHeight: 44)
                        .padding(.horizontal, 16)

                        HIGCardDivider().padding(.leading, 16)

                        Button {
                            let host = Self.normalizedNetworkInput(manualHost)
                            let port = Self.normalizedNetworkInput(manualPort)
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
    private static func normalizedNetworkInput(_ value: String) -> String {
        value.trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: "٫", with: ".")
            .map { character in
                if let digit = character.wholeNumberValue, (0...9).contains(digit) {
                    return String(digit)
                }
                return String(character)
            }
            .joined()
    }
}

/// Elastic swipe action row for paired remote devices inside a ScrollView:
/// - Drag toward the trailing edge to expose Rename on the leading edge.
/// - Drag toward the leading edge to reach the threshold for removal (red full-bleed
///   background) that triggers a brief undoable countdown instead of exposing two actions.
private struct PairedDeviceSwipeRow<Content: View>: View {
    let deviceId: String
    let hapticsEnabled: Bool
    @Binding var openSwipeDeviceId: String?
    let onRename: () -> Void
    let onDelete: () -> Void
    @ViewBuilder let content: () -> Content

    @Environment(\.layoutDirection) private var layoutDirection
    @State private var rowSize: CGSize = CGSize(width: 340, height: 96)
    @State private var offset: CGFloat = 0
    @State private var dragStartOffset: CGFloat?
    @State private var isHorizontalDrag = false
    @State private var crossedDeleteThreshold = false

    // Gesture coordinates are physical. Keep the state in leading/trailing coordinates.
    private var horizontalDirection: CGFloat {
        layoutDirection == .rightToLeft ? -1 : 1
    }

    /// Exact 1:1 square width matching the row's measured height.
    private var renameSquareWidth: CGFloat {
        max(72, rowSize.height)
    }

    /// Proportional drag distance required to trigger undoable deletion.
    private var deleteThreshold: CGFloat {
        max(renameSquareWidth * 1.15, rowSize.width * 0.42)
    }

    var body: some View {
        let deleteArmed = (-offset) >= deleteThreshold
        let renameFillWidth = max(renameSquareWidth, offset)
        let deleteFillWidth = max(0, -offset)

        ZStack {
            // Leading backdrop: full-height Rename action.
            if offset > 0.5 {
                HStack(spacing: 0) {
                    Button {
                        close()
                        onRename()
                    } label: {
                        ZStack {
                            Rectangle()
                                .fill(Color.accentColor)
                            VStack(spacing: 5) {
                                Image(systemName: "pencil")
                                    .font(.system(size: 17, weight: .semibold))
                                Text("改名")
                                    .font(.caption.weight(.semibold))
                            }
                            .foregroundStyle(.white)
                            .frame(width: renameSquareWidth)
                        }
                        .frame(width: renameFillWidth)
                        .frame(maxHeight: .infinity)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)

                    Spacer(minLength: 0)
                }
                .environment(\.layoutDirection, layoutDirection)
            }

            // Trailing backdrop: proportional swipe-to-delete background.
            if offset < -0.5 {
                HStack(spacing: 0) {
                    Spacer(minLength: 0)
                    ZStack(alignment: .trailing) {
                        Rectangle()
                            .fill(deleteArmed ? Color.red : Color.red.opacity(0.86))
                        VStack(spacing: 5) {
                            Image(systemName: deleteArmed ? "trash.fill" : "trash")
                                .font(.system(size: deleteArmed ? 19 : 16, weight: .semibold))
                                .scaleEffect(deleteArmed ? 1.12 : 1.0)
                            Text(localizedUIString(deleteArmed ? "松开删除" : "滑动删除"))
                                .font(.caption2.weight(.semibold))
                                .lineLimit(1)
                        }
                        .foregroundStyle(.white)
                        .frame(width: min(deleteFillWidth, max(renameSquareWidth, 88)))
                        .padding(.trailing, 4)
                    }
                    .frame(width: deleteFillWidth)
                    .frame(maxHeight: .infinity)
                    .animation(.easeOut(duration: 0.14), value: deleteArmed)
                }
                .environment(\.layoutDirection, layoutDirection)
            }

            content()
                .environment(\.layoutDirection, layoutDirection)
                .background(
                    GeometryReader { proxy in
                        Color.clear
                            .onAppear { rowSize = proxy.size }
                            .onChange(of: proxy.size) { newSize in
                                if newSize.width > 0 && newSize.height > 0 {
                                    rowSize = newSize
                                }
                            }
                    }
                )
                .contentShape(Rectangle())
                .onTapGesture {
                    if abs(offset) > 1 {
                        close()
                    }
                }
                .offset(x: offset * horizontalDirection)
                .zIndex(1)
                .simultaneousGesture(
                    DragGesture(minimumDistance: 14, coordinateSpace: .global)
                        .onChanged { value in
                            let dx = value.translation.width * horizontalDirection
                            let dy = value.translation.height
                            if dragStartOffset == nil {
                                // Only claim the gesture when clearly horizontal so vertical ScrollView stays smooth.
                                guard abs(dx) > abs(dy) * 1.35 else { return }
                                dragStartOffset = offset
                                isHorizontalDrag = true
                            }
                            guard isHorizontalDrag, let start = dragStartOffset else { return }
                            let raw = start + dx
                            if raw >= 0 {
                                // 1:1 tracking up to the square width, then rubber-band resistance for elastic overscroll.
                                if raw <= renameSquareWidth {
                                    offset = raw
                                } else {
                                    let over = raw - renameSquareWidth
                                    offset = renameSquareWidth + min(52, over * 0.36)
                                }
                                crossedDeleteThreshold = false
                            } else {
                                // Track toward the leading edge up to the delete threshold.
                                let absRaw = -raw
                                let maxDrag = max(deleteThreshold + 64, rowSize.width * 0.72)
                                if absRaw <= deleteThreshold {
                                    offset = raw
                                } else {
                                    let over = absRaw - deleteThreshold
                                    offset = -min(maxDrag, deleteThreshold + over * 0.55)
                                }
                                let nowCrossed = (-offset) >= deleteThreshold
                                if nowCrossed && !crossedDeleteThreshold {
                                    triggerThresholdHaptic()
                                }
                                crossedDeleteThreshold = nowCrossed
                            }
                        }
                        .onEnded { value in
                            defer {
                                dragStartOffset = nil
                                isHorizontalDrag = false
                                crossedDeleteThreshold = false
                            }
                            guard isHorizontalDrag else { return }
                            let predicted = offset + value.predictedEndTranslation.width * horizontalDirection * 0.18
                            if (-offset) >= deleteThreshold || (-predicted) >= deleteThreshold * 1.08 {
                                withAnimation(.spring(response: 0.24, dampingFraction: 0.85)) {
                                    offset = 0
                                    if openSwipeDeviceId == deviceId {
                                        openSwipeDeviceId = nil
                                    }
                                }
                                onDelete()
                            } else if predicted > renameSquareWidth * 0.42 {
                                withAnimation(.spring(response: 0.34, dampingFraction: 0.72)) {
                                    offset = renameSquareWidth
                                    openSwipeDeviceId = deviceId
                                }
                            } else {
                                withAnimation(.spring(response: 0.32, dampingFraction: 0.78)) {
                                    offset = 0
                                    if openSwipeDeviceId == deviceId {
                                        openSwipeDeviceId = nil
                                    }
                                }
                            }
                        }
                )
        }
        .environment(\.layoutDirection, .leftToRight)
        .clipped()
        .onChange(of: openSwipeDeviceId) { currentOpen in
            if currentOpen != deviceId && abs(offset) > 0.5 {
                withAnimation(.spring(response: 0.28, dampingFraction: 0.82)) {
                    offset = 0
                }
            }
        }
    }

    private func close() {
        withAnimation(.spring(response: 0.28, dampingFraction: 0.82)) {
            offset = 0
            if openSwipeDeviceId == deviceId {
                openSwipeDeviceId = nil
            }
        }
    }

    private func triggerThresholdHaptic() {
        guard hapticsEnabled else { return }
        #if canImport(UIKit)
        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        #endif
    }
}

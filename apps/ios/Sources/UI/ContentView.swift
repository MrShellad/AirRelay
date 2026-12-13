import SwiftUI

/// Main native iOS interface for discovering/pairing PCs and streaming microphone audio over QUIC.
struct ContentView: View {
    @ObservedObject var coordinator: AirRelayCoordinator

    var body: some View {
        NavigationStack {
            List {
                if let bannerError = coordinator.bannerError {
                    Section {
                        HStack(alignment: .top, spacing: 10) {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .foregroundStyle(.orange)
                            Text(bannerError)
                                .font(.footnote)
                            Spacer()
                            Button("关闭") {
                                coordinator.dismissBannerError()
                            }
                            .font(.footnote)
                        }
                    }
                }

                streamingSection
                pairedDevicesSection
                discoveredPeersSection
                diagnosticsSection
                localStatusSection
            }
            .listStyle(.insetGrouped)
            .navigationTitle("AirRelay")
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button {
                        coordinator.showManualConnectSheet = true
                    } label: {
                        Label("手动连接", systemImage: "plus")
                    }
                }
                ToolbarItem(placement: .topBarTrailing) {
                    Button {
                        coordinator.refreshDiscovery()
                    } label: {
                        Label("刷新", systemImage: "arrow.clockwise")
                    }
                }
            }
            .refreshable {
                coordinator.refreshDiscovery()
            }
            .sheet(isPresented: $coordinator.showManualConnectSheet) {
                ManualConnectSheetView { address in
                    coordinator.beginManualPairing(address: address)
                }
            }
            .sheet(item: Binding(
                get: { coordinator.snapshot?.activePairing },
                set: { _ in }
            )) { activePairing in
                PairingSheetView(
                    pairing: activePairing,
                    onConfirm: { coordinator.confirmPairing() },
                    onReject: { coordinator.rejectPairing() }
                )
            }
        }
    }

    @ViewBuilder
    private var streamingSection: some View {
        let streaming = coordinator.snapshot?.streaming ?? .empty
        Section("麦克风推流") {
            VStack(alignment: .leading, spacing: 12) {
                HStack {
                    Label(streaming.statusLabel, systemImage: streaming.active ? "mic.fill" : "mic.slash")
                        .font(.headline)
                        .foregroundStyle(statusColor(for: streaming.status))
                    Spacer()
                    if streaming.active {
                        Button(role: .destructive) {
                            coordinator.stopMicStream()
                        } label: {
                            Text("停止推流")
                        }
                        .buttonStyle(.borderedProminent)
                        .controlSize(.small)
                    }
                }

                if let targetName = streaming.targetDeviceName {
                    Text("目标电脑：\(targetName)（\(streaming.targetAddress ?? "—")）")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                } else {
                    Text("请在下方已配对电脑中点击“开始推麦”。支持息屏后台保持推流。")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }

                AudioLevelMeterView(levelL: streaming.levelL, levelR: streaming.levelR)

                if streaming.active {
                    HStack(spacing: 16) {
                        metricBadge(
                            title: "延迟",
                            value: streaming.latencyMs.map { "\($0) ms" } ?? "—"
                        )
                        metricBadge(
                            title: "码率",
                            value: streaming.measuredBitrateBps.map { "\($0 / 1000) kbps" } ?? "—"
                        )
                        metricBadge(
                            title: "已发包",
                            value: "\(streaming.packetsSent)"
                        )
                        metricBadge(
                            title: "丢弃帧",
                            value: "\(streaming.droppedTxFrames)"
                        )
                    }
                    .padding(.top, 2)
                }
            }
            .padding(.vertical, 4)

            Picker("音频编码质量", selection: Binding(
                get: { coordinator.selectedBitrate },
                set: { coordinator.updateBitrate($0) }
            )) {
                ForEach(AudioBitratePreset.allCases) { preset in
                    Text(preset.label).tag(preset)
                }
            }

            Toggle(isOn: Binding(
                get: { coordinator.encryptedTransport },
                set: { coordinator.updateEncryptedTransport($0) }
            )) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("局域网加密传输 (QUIC)")
                    Text("默认关闭以使用免加密低延迟局域网 UDP 秒连")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }

            if streaming.active {
                Toggle(isOn: Binding(
                    get: { coordinator.testToneEnabled },
                    set: { coordinator.updateTestToneEnabled($0) }
                )) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("440Hz 纯音调试源")
                        Text("替代麦克风发送纯正弦波，用于快速区分采集问题与网络/PC 播放问题")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }
            }
        }
    }

    @ViewBuilder
    private var pairedDevicesSection: some View {
        let paired = coordinator.snapshot?.pairedDevices ?? []
        Section("已配对电脑") {
            if paired.isEmpty {
                Text("暂无已配对电脑。先在下方局域网列表中选择一台电脑完成 6 位验证码配对。")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
            } else {
                ForEach(paired) { device in
                    HStack(spacing: 12) {
                        Image(systemName: "desktopcomputer")
                            .font(.title3)
                            .foregroundStyle(device.online ? Color.accentColor : Color.secondary)

                        VStack(alignment: .leading, spacing: 2) {
                            HStack(spacing: 6) {
                                Text(device.displayName)
                                    .font(.body.weight(.medium))
                                if device.online {
                                    Text("在线")
                                        .font(.caption2.weight(.semibold))
                                        .padding(.horizontal, 6)
                                        .padding(.vertical, 2)
                                        .background(Color.green.opacity(0.15), in: Capsule())
                                        .foregroundStyle(.green)
                                }
                            }
                            Text("\(device.address) · \(device.transportBadge)")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }

                        Spacer()

                        if device.isStreamingTarget {
                            Button("停止", role: .destructive) {
                                coordinator.stopMicStream()
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.small)
                        } else {
                            Button("开始推麦") {
                                coordinator.startMicStream(to: device.deviceId)
                            }
                            .buttonStyle(.borderedProminent)
                            .controlSize(.small)
                        }
                    }
                    .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                        Button("取消配对", role: .destructive) {
                            coordinator.revokePairing(deviceId: device.deviceId)
                        }
                    }
                }
            }
        }
    }

    @ViewBuilder
    private var discoveredPeersSection: some View {
        let unpaired = (coordinator.snapshot?.discoveredPeers ?? []).filter { !$0.isPaired }
        Section {
            if unpaired.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    Text("正在通过 Bonjour 扫描同一局域网内的电脑...")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                    Text("如果路由器屏蔽了组播，可点击右上角“+”手动输入电脑 IP 与端口。")
                        .font(.caption)
                        .foregroundStyle(.tertiary)
                }
                .padding(.vertical, 4)
            } else {
                ForEach(unpaired) { peer in
                    HStack(spacing: 12) {
                        Image(systemName: peer.deviceKind == "windows" ? "pc" : "laptopcomputer")
                            .font(.title3)
                            .foregroundStyle(.secondary)

                        VStack(alignment: .leading, spacing: 2) {
                            Text(peer.deviceName)
                                .font(.body.weight(.medium))
                            Text("\(peer.address) · \(peer.transportBadge) · v\(peer.protocolVersion)")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }

                        Spacer()

                        if peer.compatible {
                            Button("配对") {
                                coordinator.beginPairing(deviceId: peer.deviceId)
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.small)
                        } else {
                            Text("版本不兼容")
                                .font(.caption)
                                .foregroundStyle(.red)
                        }
                    }
                }
            }
        } header: {
            Text("局域网发现")
        } footer: {
            if let outcome = coordinator.snapshot?.lastPairingOutcome {
                Text(outcome)
            }
        }
    }

    @ViewBuilder
    private var diagnosticsSection: some View {
        let streaming = coordinator.snapshot?.streaming ?? .empty
        let cap = coordinator.captureDiagnostics
        Section("音频采集与推流诊断") {
            LabeledContent("采集引擎", value: cap.backend)
            LabeledContent(
                "硬件采样 / 缓冲",
                value: cap.hardwareSampleRateHz > 0
                    ? "\(Int(cap.hardwareSampleRateHz)) Hz · \(String(format: "%.1f", cap.hardwareBufferMs)) ms"
                    : "—"
            )
            LabeledContent(
                "采集回调 (帧数 / 间隔)",
                value: cap.callbackCount > 0
                    ? "\(cap.lastFrameCount) 帧 · \(String(format: "%.1f", cap.avgCallbackIntervalMs)) ms"
                    : "—"
            )
            LabeledContent(
                "入队 / 丢弃 / 渲染错",
                value: "\(streaming.pushedFrames) / \(streaming.droppedTxFrames) / \(cap.renderErrors)"
            )
            Button {
                coordinator.copyDiagnosticsReport()
            } label: {
                Label(
                    coordinator.copiedDiagnosticsNotice ? "已复制诊断报告" : "复制诊断报告",
                    systemImage: coordinator.copiedDiagnosticsNotice ? "checkmark.circle.fill" : "doc.on.doc"
                )
            }
        }
    }

    @ViewBuilder
    private var localStatusSection: some View {
        Section("本机状态") {
            LabeledContent("设备名称", value: coordinator.snapshot?.localDeviceName ?? "—")
            LabeledContent("服务端口", value: coordinator.snapshot.map { "\($0.servicePort)" } ?? "—")
            LabeledContent("局域网广播", value: coordinator.bonjourPublishing ? "已发布 (_airrelay._udp)" : "未就绪")
            HStack {
                LabeledContent("麦克风权限", value: coordinator.micPermission.label)
                if coordinator.micPermission == .denied {
                    Button("前往设置") {
                        coordinator.openSystemSettings()
                    }
                    .font(.footnote)
                }
            }
        }
    }

    private func metricBadge(title: String, value: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title)
                .font(.caption2)
                .foregroundStyle(.secondary)
            Text(value)
                .font(.caption.monospacedDigit().weight(.medium))
        }
    }

    private func statusColor(for status: String) -> Color {
        switch status {
        case "connected":
            return .green
        case "connecting", "reconnecting":
            return .orange
        case "rejected_unpaired":
            return .red
        default:
            return .primary
        }
    }
}

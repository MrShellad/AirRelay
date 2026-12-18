import SwiftUI

/// Standalone Diagnostics Detail View (accessed from Settings or the top-right status pill).
struct DiagnosticsView: View {
    @ObservedObject var coordinator: AirRelayCoordinator
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass

    var body: some View {
        let streaming = coordinator.snapshot?.streaming ?? .empty
        let receiving = coordinator.snapshot?.receiving ?? .empty
        let cap = coordinator.captureDiagnostics

        ScrollView(.vertical, showsIndicators: false) {
            Group {
                if horizontalSizeClass == .regular {
                    HStack(alignment: .top, spacing: 18) {
                        VStack(spacing: 18) {
                            telemetryOverviewCard(streaming: streaming, receiving: receiving)
                            captureDiagnosticsSection(streaming: streaming, receiving: receiving, cap: cap)
                        }
                        .frame(maxWidth: .infinity)

                        VStack(spacing: 18) {
                            permissionChecklistSection
                            eventLogSection
                        }
                        .frame(maxWidth: .infinity)
                    }
                } else {
                    VStack(spacing: 18) {
                        telemetryOverviewCard(streaming: streaming, receiving: receiving)
                        captureDiagnosticsSection(streaming: streaming, receiving: receiving, cap: cap)
                        permissionChecklistSection
                        eventLogSection
                    }
                }
            }
            .frame(maxWidth: horizontalSizeClass == .regular ? 1120 : .infinity)
            .frame(maxWidth: .infinity)
            .padding(.horizontal, horizontalSizeClass == .regular ? 24 : 16)
            .padding(.top, 12)
            .padding(.bottom, 28)
        }
        .background(Color(.systemGroupedBackground).ignoresSafeArea())
        .navigationTitle("运行状态与诊断")
        .navigationBarTitleDisplayMode(.inline)
    }

    private func telemetryOverviewCard(
        streaming: IosStreamingStatus,
        receiving: IosReceivingStatus
    ) -> some View {
        let latencyMs = coordinator.effectiveLatencyMs
        let measuredBps = streaming.measuredBitrateBps
            ?? receiving.measuredBitrateBps
            ?? (coordinator.videoTelemetry.bitrateBps > 0 ? coordinator.videoTelemetry.bitrateBps : nil)
        return HIGCard {
            VStack(alignment: .leading, spacing: 14) {
                HStack(spacing: 8) {
                    Text("实时链路遥测")
                        .font(.headline)
                    Spacer()
                    HIGBadgePill(
                        text: streaming.encryptedTransport ? "QUIC Datagram" : "LAN UDP",
                        foreground: .cyan,
                        background: Color.cyan.opacity(0.15)
                    )
                }

                HStack(spacing: 8) {
                    statTile(
                        title: "单程延迟",
                        value: latencyMs.map { "\($0) ms" } ?? "—",
                        tint: latencyMs == nil ? .secondary : .green
                    )
                    statTile(
                        title: "实时码率",
                        value: measuredBps.map { AudioBitratePreset.formatMeasuredBitrate($0) } ?? "—",
                        tint: .primary
                    )
                    statTile(
                        title: "发送丢弃帧",
                        value: "\(streaming.droppedTxFrames + coordinator.videoTelemetry.droppedFrames)",
                        tint: (streaming.droppedTxFrames + coordinator.videoTelemetry.droppedFrames) == 0 ? Color.accentColor : .orange
                    )
                }

                HIGCardDivider()

                HStack(spacing: 8) {
                    Text("当前活动管线")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    Spacer()
                    Text(pipelineDescription(streaming: streaming, receiving: receiving))
                        .font(.caption.monospaced().weight(.medium))
                        .foregroundStyle(.cyan)
                        .lineLimit(1)
                }
            }
        }
    }

    private func statTile(title: String, value: String, tint: Color) -> some View {
        VStack(spacing: 5) {
            Text(LocalizedStringKey(title))
                .font(.caption2)
                .foregroundStyle(.secondary)
                .lineLimit(1)
            Text(localizedUIString(value))
                .font(.subheadline.bold().monospacedDigit())
                .foregroundStyle(tint)
                .lineLimit(1)
                .minimumScaleFactor(0.8)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 10)
        .padding(.horizontal, 6)
        .background(
            Color(.tertiarySystemFill).opacity(0.7),
            in: RoundedRectangle(cornerRadius: 12, style: .continuous)
        )
    }

    private func captureDiagnosticsSection(
        streaming: IosStreamingStatus,
        receiving: IosReceivingStatus,
        cap: MicrophoneCaptureDiagnostics
    ) -> some View {
        VStack(spacing: 8) {
            HIGSectionHeader("音频引擎与调试") {
                HStack(spacing: 14) {
                    Button {
                        coordinator.resetDiagnostics()
                    } label: {
                        Label("重置", systemImage: "arrow.counterclockwise")
                            .font(.caption.weight(.medium))
                            .foregroundStyle(.secondary)
                    }

                    Button {
                        coordinator.copyDiagnosticsReport()
                    } label: {
                        Label(
                            coordinator.copiedDiagnosticsNotice ? "已复制" : "复制报告",
                            systemImage: coordinator.copiedDiagnosticsNotice ? "checkmark.circle.fill" : "doc.on.doc"
                        )
                        .font(.caption.weight(.medium))
                        .foregroundStyle(Color.accentColor)
                    }
                }
            }

            HIGCard(padding: 0) {
                VStack(spacing: 0) {
                    diagnosticRow(title: "采集引擎", value: cap.backend)
                    HIGCardDivider().padding(.leading, 16)
                    diagnosticRow(
                        title: "硬件采样 / 缓冲",
                        value: cap.hardwareSampleRateHz > 0
                            ? "\(Int(cap.hardwareSampleRateHz)) Hz · \(String(format: "%.1f", cap.hardwareBufferMs)) ms"
                            : "待串流"
                    )
                    HIGCardDivider().padding(.leading, 16)
                    diagnosticRow(
                        title: "回调帧数 / 平均间隔",
                        value: cap.callbackCount > 0
                            ? localizedUIFormat("%@ 帧 · %@ ms", String(cap.lastFrameCount), String(format: "%.1f", cap.avgCallbackIntervalMs))
                            : "—"
                    )
                    HIGCardDivider().padding(.leading, 16)
                    diagnosticRow(
                        title: "已发包 / 入队帧 / 渲染错",
                        value: "\(streaming.packetsSent) / \(streaming.pushedFrames) / \(cap.renderErrors)"
                    )
                    HIGCardDivider().padding(.leading, 16)
                    diagnosticRow(
                        title: "PC 下行 (缓冲 / 收包 / 溢出)",
                        value: receiving.enabled
                            ? "\(receiving.bufferDepthMs) ms / \(receiving.packetsReceived) / \(receiving.overflowDrops)"
                            : "未开启"
                    )
                    HIGCardDivider().padding(.leading, 16)
                    diagnosticRow(
                        title: "播放回调 / 有效帧 / 启动耗时",
                        value: coordinator.playbackDiagnostics.running
                            ? "\(coordinator.playbackDiagnostics.callbackCount) / \(coordinator.playbackDiagnostics.nonSilentCallbacks) / \(coordinator.playbackDiagnostics.startDurationMs) ms"
                            : "未运行"
                    )
                    HIGCardDivider().padding(.leading, 16)
                    diagnosticRow(
                        title: "视频 H.264 编码",
                        value: coordinator.videoTelemetry.active
                            ? "\(coordinator.videoTelemetry.resolutionLabel) · \(coordinator.videoTelemetry.fps) fps · \(AudioBitratePreset.formatMeasuredBitrate(coordinator.videoTelemetry.bitrateBps))"
                            : "未开启"
                    )
                    HIGCardDivider().padding(.leading, 16)
                    diagnosticRow(
                        title: "音频会话 / 系统音量",
                        value: coordinator.audioSessionSummary
                    )
                    HIGCardDivider().padding(.leading, 16)
                    diagnosticRow(
                        title: "主线程轮询 / 路由变更次数",
                        value: "\(String(format: "%.1f", coordinator.lastPollDurationMs)) ms / \(coordinator.routeChangeCount)"
                    )

                    if streaming.active {
                        HIGCardDivider().padding(.leading, 16)
                        Toggle(isOn: Binding(
                            get: { coordinator.testToneEnabled },
                            set: { coordinator.updateTestToneEnabled($0) }
                        )) {
                            VStack(alignment: .leading, spacing: 6) {
                                Text("440Hz 纯音调试源")
                                    .font(.subheadline.weight(.medium))
                                Text("绕开麦克风发送标准正弦波，用于快速二分排查")
                                    .font(.caption2)
                                    .foregroundStyle(.secondary)
                                    .lineSpacing(3)
                            }
                        }
                        .tint(.cyan)
                        .padding(.horizontal, 16)
                        .padding(.vertical, 14)
                    }
                }
            }
        }
    }

    private var permissionChecklistSection: some View {
        VStack(spacing: 8) {
            HIGSectionHeader("系统权限与路由自检清单")

            HIGCard(padding: 0) {
                VStack(spacing: 0) {
                    HStack(spacing: 8) {
                        Text("麦克风采集权限")
                            .font(.subheadline)
                        Spacer()
                        if coordinator.micPermission == .denied {
                            Button("前往设置") {
                                coordinator.openSystemSettings()
                            }
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(.red)
                        } else {
                            HIGBadgePill(
                                text: localizedUIString(coordinator.micPermission.label),
                                foreground: coordinator.micPermission == .granted ? .green : .secondary,
                                background: (coordinator.micPermission == .granted ? Color.green : Color.secondary).opacity(0.15)
                            )
                        }
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 12)

                    HIGCardDivider().padding(.leading, 16)

                    HStack(spacing: 8) {
                        Text("相机视频采集权限")
                            .font(.subheadline)
                        Spacer()
                        if coordinator.cameraPermission == .denied {
                            Button("前往设置") {
                                coordinator.openSystemSettings()
                            }
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(.red)
                        } else {
                            HIGBadgePill(
                                text: localizedUIString(coordinator.cameraPermission.label),
                                foreground: coordinator.cameraPermission == .granted ? .green : .secondary,
                                background: (coordinator.cameraPermission == .granted ? Color.green : Color.secondary).opacity(0.15)
                            )
                        }
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 14)

                    HIGCardDivider().padding(.leading, 16)

                    HStack(spacing: 8) {
                        Text("后台音频会话 (AVAudioSession)")
                            .font(.subheadline)
                            .lineLimit(1)
                        Spacer()
                        HIGBadgePill(
                            text: "MixWithOthers",
                            foreground: .green,
                            background: Color.green.opacity(0.15)
                        )
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 12)

                    HIGCardDivider().padding(.leading, 16)

                    HStack(spacing: 8) {
                        Text("局域网 Bonjour 广播")
                            .font(.subheadline)
                        Spacer()
                        HIGBadgePill(
                            text: localizedUIString(coordinator.bonjourPublishing ? "已发布 · _airrelay._udp" : "未就绪"),
                            foreground: coordinator.bonjourPublishing ? .green : .orange,
                            background: (coordinator.bonjourPublishing ? Color.green : Color.orange).opacity(0.15)
                        )
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 12)
                }
            }
        }
    }

    private var eventLogSection: some View {
        VStack(spacing: 8) {
            HIGSectionHeader("实时事件诊断日志") {
                if coordinator.diagnosticLoggingEnabled {
                    Button("清空") {
                        coordinator.clearEventLogs()
                    }
                    .font(.caption.weight(.medium))
                    .foregroundStyle(Color.accentColor)
                }
            }

            HIGCard(padding: 14) {
                VStack(alignment: .leading, spacing: 12) {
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

                    if coordinator.diagnosticLoggingEnabled {
                        HIGCardDivider()
                        if coordinator.eventLogs.isEmpty {
                            Text("暂无事件日志")
                                .font(.caption.monospaced())
                                .foregroundStyle(.secondary)
                        } else {
                            VStack(alignment: .leading, spacing: 10) {
                                ForEach(coordinator.eventLogs.prefix(20)) { entry in
                                    HStack(alignment: .top, spacing: 8) {
                                        Text(entry.timestamp)
                                            .font(.caption2.monospacedDigit())
                                            .foregroundStyle(entry.isWarning ? Color.orange : Color.cyan)
                                        Text(entry.message)
                                            .font(.caption2.monospaced())
                                            .foregroundStyle(entry.isWarning ? Color.orange : Color.secondary)
                                            .lineSpacing(3)
                                            .fixedSize(horizontal: false, vertical: true)
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    private func diagnosticRow(title: String, value: String) -> some View {
        HStack(spacing: 8) {
            Text(LocalizedStringKey(title))
                .font(.subheadline)
            Spacer()
            Text(localizedUIString(value))
                .font(.caption.monospacedDigit())
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.trailing)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 13)
    }

    private func pipelineDescription(
        streaming: IosStreamingStatus,
        receiving: IosReceivingStatus
    ) -> String {
        let txCodec = streaming.codec ?? coordinator.selectedBitrate.shortLabel
        let rxCodec = receiving.codec ?? coordinator.selectedBitrate.shortLabel

        if streaming.active && receiving.active {
            return localizedUIFormat("双向串流 · %@", txCodec)
        }
        if streaming.active {
            let source = streaming.testToneEnabled ? "440Hz 纯音" : "RemoteIO 48kHz"
            return "\(source) · \(txCodec)"
        }
        if receiving.active {
            return localizedUIFormat("接收 PC · %@", rxCodec)
        }
        if coordinator.videoTelemetry.active {
            let fps = coordinator.videoTelemetry.fps
            let fpsText = fps > 0 ? " \(fps)fps" : ""
            return localizedUIFormat("视频推流 · %@%@", coordinator.videoTelemetry.resolutionLabel, fpsText)
        }
        if coordinator.isSessionActive {
            return localizedUIFormat("串流待命 · %@", coordinator.selectedBitrate.shortLabel)
        }
        return localizedUIFormat("待机中 · %@", coordinator.selectedBitrate.label)
    }
}

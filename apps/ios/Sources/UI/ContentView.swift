import SwiftUI

/// Root Apple HIG iOS shell built strictly with Apple's native `TabView`, `Tab`, and `NavigationStack`.
/// When compiled with Xcode 26 (`iPhoneOS26` SDK), iOS 26 automatically renders the system
/// Liquid Glass floating island tab bar and scroll-reactive minimization without any custom tab bar.
struct ContentView: View {
    @ObservedObject var coordinator: AirRelayCoordinator
    @Environment(\.horizontalSizeClass) private var horizontalSizeClass
    @Environment(\.scenePhase) private var scenePhase

    private func localizedTabTitle(_ tab: AppTab) -> String {
        NSLocalizedString(tab.title, comment: "Main tab title")
    }

    var body: some View {
        rootTabView
            .background(
                SystemBroadcastTriggerHost(controller: coordinator.broadcastTriggerController)
                    .frame(width: 1, height: 1)
                    .allowsHitTesting(false)
            )
            .onChange(of: coordinator.currentTab) { _ in
                coordinator.notifyTabSelected()
            }
            .onChange(of: scenePhase) { newPhase in
                coordinator.handleScenePhaseChanged(newPhase)
            }
            .preferredColorScheme(coordinator.preferredColorScheme)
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
            .sheet(isPresented: $coordinator.showDiagnosticsSheet) {
                NavigationStack {
                    DiagnosticsView(coordinator: coordinator)
                        .toolbar {
                            ToolbarItem(placement: .topBarTrailing) {
                                Button("完成") {
                                    coordinator.showDiagnosticsSheet = false
                                }
                                .fontWeight(.semibold)
                            }
                        }
                }
            }
    }

    @ViewBuilder
    private var rootTabView: some View {
        #if compiler(>=6.2)
        if #available(iOS 26.0, *) {
            modernTabView
                .tabBarMinimizeBehavior(.onScrollDown)
        } else if #available(iOS 18.0, *) {
            modernTabView
        } else {
            legacyTabView
        }
        #else
        if #available(iOS 18.0, *) {
            modernTabView
        } else {
            legacyTabView
        }
        #endif
    }

    @available(iOS 18.0, *)
    private var modernTabView: some View {
        TabView(selection: $coordinator.currentTab) {
            Tab(localizedTabTitle(.stream), systemImage: AppTab.stream.symbolName, value: AppTab.stream) {
                tabPage(for: .stream) {
                    StreamTabView(coordinator: coordinator)
                }
            }

            Tab(localizedTabTitle(.video), systemImage: AppTab.video.symbolName, value: AppTab.video) {
                tabPage(for: .video) {
                    VideoTabView(coordinator: coordinator)
                }
            }

            Tab(localizedTabTitle(.devices), systemImage: AppTab.devices.symbolName, value: AppTab.devices) {
                tabPage(for: .devices) {
                    DevicesTabView(coordinator: coordinator)
                }
            }

            Tab(localizedTabTitle(.settings), systemImage: AppTab.settings.symbolName, value: AppTab.settings) {
                tabPage(for: .settings) {
                    SettingsTabView(coordinator: coordinator)
                }
            }
        }
    }

    private var legacyTabView: some View {
        TabView(selection: $coordinator.currentTab) {
            tabPage(for: .stream) {
                StreamTabView(coordinator: coordinator)
            }
            .tabItem {
                Label(localizedTabTitle(.stream), systemImage: AppTab.stream.symbolName)
            }
            .tag(AppTab.stream)

            tabPage(for: .video) {
                VideoTabView(coordinator: coordinator)
            }
            .tabItem {
                Label(localizedTabTitle(.video), systemImage: AppTab.video.symbolName)
            }
            .tag(AppTab.video)

            tabPage(for: .devices) {
                DevicesTabView(coordinator: coordinator)
            }
            .tabItem {
                Label(localizedTabTitle(.devices), systemImage: AppTab.devices.symbolName)
            }
            .tag(AppTab.devices)

            tabPage(for: .settings) {
                SettingsTabView(coordinator: coordinator)
            }
            .tabItem {
                Label(localizedTabTitle(.settings), systemImage: AppTab.settings.symbolName)
            }
            .tag(AppTab.settings)
        }
    }

    @ViewBuilder
    private func tabPage<Content: View>(
        for tab: AppTab,
        @ViewBuilder content: () -> Content
    ) -> some View {
        let streaming = coordinator.snapshot?.streaming ?? .empty
        let receiving = coordinator.snapshot?.receiving ?? .empty
        let maxContentWidth: CGFloat = (horizontalSizeClass == .regular)
            ? (tab == .video ? 1120 : 760)
            : .infinity

        NavigationStack {
            ScrollView(.vertical, showsIndicators: false) {
                VStack(spacing: 14) {
                    if let tally = coordinator.snapshot?.inboundTally, tally.isActive {
                        tallyBanner(tally)
                            .transition(.opacity.combined(with: .scale(scale: 0.98)))
                    }
                    if let bannerError = coordinator.bannerError {
                        errorBanner(message: bannerError)
                    }
                    content()
                }
                .animation(.easeInOut(duration: 0.2), value: coordinator.snapshot?.inboundTally)
                .frame(maxWidth: maxContentWidth)
                .frame(maxWidth: .infinity)
                .padding(.horizontal, horizontalSizeClass == .regular ? 24 : 16)
                .padding(.top, 8)
                .padding(.bottom, 24)
            }
            .background(Color(.systemGroupedBackground).ignoresSafeArea())
            .safeAreaInset(edge: .bottom, spacing: 0) {
                if tab == .stream {
                    StreamPrimaryActionButton(coordinator: coordinator)
                        .frame(maxWidth: maxContentWidth)
                        .frame(maxWidth: .infinity)
                        .padding(.horizontal, horizontalSizeClass == .regular ? 24 : 16)
                        .padding(.top, 10)
                        .padding(.bottom, 10)
                        .background(
                            LinearGradient(
                                colors: [
                                    Color(.systemGroupedBackground).opacity(0),
                                    Color(.systemGroupedBackground).opacity(0.92),
                                    Color(.systemGroupedBackground)
                                ],
                                startPoint: .top,
                                endPoint: .bottom
                            )
                        )
                }
            }
            .refreshable {
                coordinator.refreshDiscovery()
                coordinator.refreshInputDevices(configureSessionIfNeeded: false)
            }
            .navigationTitle(localizedTabTitle(tab))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button {
                        coordinator.showDiagnosticsSheet = true
                    } label: {
                        HStack(spacing: 6) {
                            Circle()
                                .fill(statusDotColor(streaming: streaming, receiving: receiving))
                                .frame(width: 8, height: 8)
            Text(topStatusPillText(streaming: streaming, receiving: receiving))
                                .font(.caption.weight(.semibold).monospacedDigit())
                                .lineLimit(1)
                        }
                    }
                }
            }
        }
    }

    private func errorBanner(message: String) -> some View {
        HStack(alignment: .top, spacing: 10) {
            Image(systemName: "exclamationmark.triangle.fill")
                .foregroundStyle(.orange)
                .font(.subheadline)
            Text(localizedUIString(message))
                .font(.caption)
                .foregroundStyle(.primary)
            Spacer()
            Button("忽略") {
                coordinator.dismissBannerError()
            }
            .font(.caption.weight(.semibold))
            .foregroundStyle(.orange)
        }
        .padding(12)
        .background(
            Color.orange.opacity(0.14),
            in: RoundedRectangle(cornerRadius: 14, style: .continuous)
        )
    }

    private func statusDotColor(streaming: IosStreamingStatus, receiving: IosReceivingStatus) -> Color {
        guard coordinator.isSessionActive else {
            return Color.secondary.opacity(0.6)
        }
        if coordinator.isPausedByInterruption {
            return .orange
        }
        if streaming.active {
            switch streaming.status {
            case "connected":
                return .green
            case "connecting", "reconnecting":
                return .orange
            case "rejected_unpaired":
                return .red
            default:
                return .green
            }
        }
        if receiving.active || coordinator.playbackEnabled {
            return .cyan
        }
        return .green
    }

    private func topStatusPillText(streaming: IosStreamingStatus, receiving: IosReceivingStatus) -> String {
        guard coordinator.isSessionActive else {
            return localizedUIString("待机中")
        }
        if coordinator.isPausedByInterruption {
            return localizedUIString("通话避让中")
        }
        if streaming.active && receiving.active {
            if let ms = coordinator.effectiveLatencyMs {
                return localizedUIFormat("双向 · %d ms", ms)
            }
            return localizedUIString("双向串流")
        }
        if streaming.active {
            switch streaming.status {
            case "connected":
                if let ms = coordinator.effectiveLatencyMs {
                    return localizedUIFormat("串流 · %d ms", ms)
                }
                if let bps = streaming.measuredBitrateBps {
                    return localizedUIFormat("串流 · %@", AudioBitratePreset.formatMeasuredBitrate(bps))
                }
                return localizedUIString(streaming.encryptedTransport ? "QUIC 串流" : "直连串流")
            case "connecting":
                return localizedUIString("连接中...")
            case "reconnecting":
                return localizedUIString("重连中...")
            case "rejected_unpaired":
                return localizedUIString("未配对")
            default:
                return localizedUIString("串流中")
            }
        }
        if receiving.active {
            if let ms = coordinator.effectiveLatencyMs {
                return localizedUIFormat("接收 · %d ms", ms)
            }
            return localizedUIString("接收 PC 音频")
        }
        if coordinator.videoTelemetry.active {
            let fps = coordinator.videoTelemetry.fps
            return fps > 0 ? localizedUIFormat("视频 · %d fps", fps) : localizedUIString("视频串流")
        }
        if coordinator.isSessionCurrentlyIdle {
            if let countdown = coordinator.formattedIdleCountdown {
                return localizedUIFormat("待命 · %@", countdown)
            }
            return localizedUIString("串流待命")
        }
        return localizedUIString("串流就绪")
    }

    @ViewBuilder
    private func tallyBanner(_ tally: IosTallyState) -> some View {
        let isProgram = tally.onProgram
        let accent: Color = isProgram ? .red : .green
        let badge = isProgram ? "ON AIR" : "PREVIEW"
        let detail = localizedUIString(isProgram ? "正在被远端混音或播出" : "正在被远端监听预览")

        HStack(spacing: 8) {
            Circle()
                .fill(accent)
                .frame(width: 8, height: 8)
                .shadow(color: accent.opacity(0.6), radius: 4)
            Text(badge)
                .font(.caption2.weight(.bold).monospaced())
                .foregroundStyle(accent)
            Text(detail)
                .font(.caption.weight(.medium))
                .foregroundStyle(.primary)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
        .background(accent.opacity(0.12), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }
}

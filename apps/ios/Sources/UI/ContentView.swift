import SwiftUI

/// Root Apple HIG iOS shell built strictly with Apple's native `TabView`, `Tab`, and `NavigationStack`.
/// When compiled with Xcode 26 (`iPhoneOS26` SDK), iOS 26 automatically renders the system
/// Liquid Glass floating island tab bar and scroll-reactive minimization without any custom tab bar.
struct ContentView: View {
    @ObservedObject var coordinator: AirRelayCoordinator

    var body: some View {
        rootTabView
            .onChange(of: coordinator.currentTab) { _ in
                coordinator.notifyTabSelected()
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
            Tab(AppTab.stream.title, systemImage: AppTab.stream.symbolName, value: AppTab.stream) {
                tabPage(for: .stream) {
                    StreamTabView(coordinator: coordinator)
                }
            }

            Tab(AppTab.devices.title, systemImage: AppTab.devices.symbolName, value: AppTab.devices) {
                tabPage(for: .devices) {
                    DevicesTabView(coordinator: coordinator)
                }
            }

            Tab(AppTab.status.title, systemImage: AppTab.status.symbolName, value: AppTab.status) {
                tabPage(for: .status) {
                    StatusTabView(coordinator: coordinator)
                }
            }

            Tab(AppTab.settings.title, systemImage: AppTab.settings.symbolName, value: AppTab.settings) {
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
                Label(AppTab.stream.title, systemImage: AppTab.stream.symbolName)
            }
            .tag(AppTab.stream)

            tabPage(for: .devices) {
                DevicesTabView(coordinator: coordinator)
            }
            .tabItem {
                Label(AppTab.devices.title, systemImage: AppTab.devices.symbolName)
            }
            .tag(AppTab.devices)

            tabPage(for: .status) {
                StatusTabView(coordinator: coordinator)
            }
            .tabItem {
                Label(AppTab.status.title, systemImage: AppTab.status.symbolName)
            }
            .tag(AppTab.status)

            tabPage(for: .settings) {
                SettingsTabView(coordinator: coordinator)
            }
            .tabItem {
                Label(AppTab.settings.title, systemImage: AppTab.settings.symbolName)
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

        NavigationStack {
            ScrollView(.vertical, showsIndicators: false) {
                VStack(spacing: 14) {
                    if let bannerError = coordinator.bannerError {
                        errorBanner(message: bannerError)
                    }
                    content()
                }
                .padding(.horizontal, 16)
                .padding(.top, 8)
                .padding(.bottom, 24)
            }
            .background(Color(.systemGroupedBackground).ignoresSafeArea())
            .refreshable {
                coordinator.refreshDiscovery()
                coordinator.refreshInputDevices(configureSessionIfNeeded: false)
            }
            .navigationTitle(tab.title)
            .navigationBarTitleDisplayMode(.large)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button {
                        coordinator.currentTab = .status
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
            Text(message)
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
            return "待机中"
        }
        if streaming.active && receiving.active {
            return "双向串流"
        }
        if streaming.active {
            switch streaming.status {
            case "connected":
                if let ms = streaming.latencyMs {
                    return "串流 · \(ms) ms"
                }
                if let bps = streaming.measuredBitrateBps {
                    return "串流 · \(AudioBitratePreset.formatMeasuredBitrate(bps))"
                }
                return streaming.encryptedTransport ? "QUIC 串流" : "直连串流"
            case "connecting":
                return "连接中..."
            case "reconnecting":
                return "重连中..."
            case "rejected_unpaired":
                return "未配对"
            default:
                return "串流中"
            }
        }
        if receiving.active {
            return "接收 PC 音频"
        }
        return "串流就绪"
    }
}

import SwiftUI

/// Root Apple HIG iOS shell using Apple's native `TabView` and `NavigationStack` so iOS 26+
/// automatically renders native Liquid Glass tab bars and toolbars while iOS 16–18 renders
/// native translucent system chrome.
struct ContentView: View {
    @ObservedObject var coordinator: AirRelayCoordinator

    var body: some View {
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
                coordinator.refreshInputDevices()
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
        if receiving.active {
            return .cyan
        }
        return Color.secondary.opacity(0.6)
    }

    private func topStatusPillText(streaming: IosStreamingStatus, receiving: IosReceivingStatus) -> String {
        if streaming.active && receiving.active {
            return "双向音频"
        }
        if streaming.active {
            switch streaming.status {
            case "connected":
                if let ms = streaming.latencyMs {
                    return "推流 · \(ms) ms"
                }
                if let bps = streaming.measuredBitrateBps {
                    return "推流 · \(bps / 1000)k"
                }
                return streaming.encryptedTransport ? "QUIC 推流" : "直连推流"
            case "connecting":
                return "连接中..."
            case "reconnecting":
                return "重连中..."
            case "rejected_unpaired":
                return "未配对"
            default:
                return "推流中"
            }
        }
        if receiving.active {
            return "接收 PC 音频"
        }
        return "待机中"
    }
}

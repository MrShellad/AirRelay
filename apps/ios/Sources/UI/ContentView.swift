import SwiftUI

/// Root Apple HIG iOS shell: brand large-title header, live status pill, 4-tab content, and floating glass tab bar.
struct ContentView: View {
    @ObservedObject var coordinator: AirRelayCoordinator

    var body: some View {
        let streaming = coordinator.snapshot?.streaming ?? .empty

        VStack(spacing: 0) {
            topHeaderBar(streaming: streaming)

            ScrollView(.vertical, showsIndicators: false) {
                VStack(spacing: 14) {
                    if let bannerError = coordinator.bannerError {
                        errorBanner(message: bannerError)
                    }

                    switch coordinator.currentTab {
                    case .stream:
                        StreamTabView(coordinator: coordinator)
                    case .devices:
                        DevicesTabView(coordinator: coordinator)
                    case .status:
                        StatusTabView(coordinator: coordinator)
                    case .settings:
                        SettingsTabView(coordinator: coordinator)
                    }
                }
                .padding(.horizontal, 16)
                .padding(.top, 8)
                .padding(.bottom, 24)
            }
            .refreshable {
                coordinator.refreshDiscovery()
            }
        }
        .background(Color(.systemGroupedBackground).ignoresSafeArea())
        .safeAreaInset(edge: .bottom) {
            FloatingTabBar(selectedTab: $coordinator.currentTab) {
                coordinator.notifyTabSelected()
            }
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

    private func topHeaderBar(streaming: IosStreamingStatus) -> some View {
        HStack(spacing: 10) {
            AirRelayBrandBadge()

            Text(coordinator.currentTab.title)
                .font(.system(size: 28, weight: .bold))
                .lineLimit(1)

            Spacer()

            Button {
                coordinator.currentTab = .status
            } label: {
                HStack(spacing: 6) {
                    Circle()
                        .fill(statusDotColor(for: streaming))
                        .frame(width: 8, height: 8)
                    Text(topStatusPillText(for: streaming))
                        .font(.caption.weight(.semibold).monospacedDigit())
                        .foregroundStyle(.primary)
                        .lineLimit(1)
                }
                .padding(.horizontal, 11)
                .padding(.vertical, 6)
                .background(Color(.tertiarySystemFill), in: Capsule())
            }
            .buttonStyle(.plain)
        }
        .padding(.horizontal, 18)
        .padding(.top, 8)
        .padding(.bottom, 10)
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

    private func statusDotColor(for streaming: IosStreamingStatus) -> Color {
        switch streaming.status {
        case "connected":
            return .green
        case "connecting", "reconnecting":
            return .orange
        case "rejected_unpaired":
            return .red
        default:
            return Color.secondary.opacity(0.6)
        }
    }

    private func topStatusPillText(for streaming: IosStreamingStatus) -> String {
        guard streaming.active else { return "待机中" }
        switch streaming.status {
        case "connected":
            if let ms = streaming.latencyMs {
                return "推流中 · \(ms) ms"
            }
            if let bps = streaming.measuredBitrateBps {
                return "推流中 · \(bps / 1000)k"
            }
            return streaming.encryptedTransport ? "QUIC 推流中" : "直连推流中"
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
}

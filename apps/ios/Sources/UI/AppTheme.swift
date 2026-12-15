import SwiftUI

func localizedUIString(_ key: String) -> String {
    NSLocalizedString(key, comment: "")
}

func localizedUIFormat(_ key: String, _ arguments: CVarArg...) -> String {
    String(format: localizedUIString(key), locale: .current, arguments: arguments)
}

/// Reusable Apple HIG grouped card container matching the iOS dark/light surface hierarchy.
struct HIGCard<Content: View>: View {
    let padding: CGFloat
    let content: Content

    init(padding: CGFloat = 16, @ViewBuilder content: () -> Content) {
        self.padding = padding
        self.content = content()
    }

    var body: some View {
        content
            .padding(padding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(
                Color(.secondarySystemGroupedBackground),
                in: RoundedRectangle(cornerRadius: 18, style: .continuous)
            )
    }
}

/// Reusable section header with compact HIG typography and optional trailing accessory.
struct HIGSectionHeader<Trailing: View>: View {
    let title: String
    let trailing: Trailing

    init(_ title: String, @ViewBuilder trailing: () -> Trailing) {
        self.title = title
        self.trailing = trailing()
    }

    var body: some View {
        HStack(spacing: 8) {
            Text(LocalizedStringKey(title))
                .font(.caption.weight(.semibold))
                .foregroundStyle(.secondary)
                .textCase(.uppercase)
            Spacer()
            trailing
        }
        .padding(.horizontal, 6)
    }
}

extension HIGSectionHeader where Trailing == EmptyView {
    init(_ title: String) {
        self.title = title
        self.trailing = EmptyView()
    }
}

/// Small brand mark rendered beside the large navigation title.
struct AirRelayBrandBadge: View {
    var body: some View {
        ZStack {
            RoundedRectangle(cornerRadius: 9, style: .continuous)
                .fill(
                    LinearGradient(
                        colors: [Color(red: 0.06, green: 0.09, blue: 0.16), Color(red: 0.12, green: 0.16, blue: 0.23)],
                        startPoint: .topLeading,
                        endPoint: .bottomTrailing
                    )
                )
            Image(systemName: "mic.fill")
                .font(.system(size: 14, weight: .semibold))
                .foregroundStyle(
                    LinearGradient(
                        colors: [Color.cyan, Color.blue],
                        startPoint: .top,
                        endPoint: .bottom
                    )
                )
        }
        .frame(width: 32, height: 32)
    }
}

/// Compact pill badge used for protocol mode, permission status, and live telemetry state.
struct HIGBadgePill: View {
    let text: String
    let foreground: Color
    let background: Color

    var body: some View {
        Text(localizedUIString(text))
            .font(.caption2.weight(.semibold))
            .foregroundStyle(foreground)
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .background(background, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
            .lineLimit(1)
    }
}

/// Hairline divider indented cleanly inside grouped HIG cards.
struct HIGCardDivider: View {
    var body: some View {
        Rectangle()
            .fill(Color(.separator).opacity(0.45))
            .frame(height: 0.5)
    }
}

/// Centralized Phosphor vector device-kind icon badge (matches desktop OS/platform iconography).
struct DeviceKindIconView: View {
    let kind: PeerDeviceKind
    var boxSize: CGFloat = 32
    var iconSize: CGFloat = 16
    var cornerRadius: CGFloat = 9
    var foreground: Color = .secondary
    var background: Color = Color(.tertiarySystemFill)

    var body: some View {
        ZStack {
            RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                .fill(background)
            Image(kind.assetName)
                .renderingMode(.template)
                .resizable()
                .scaledToFit()
                .frame(width: iconSize, height: iconSize)
                .foregroundStyle(foreground)
        }
        .frame(width: boxSize, height: boxSize)
    }
}

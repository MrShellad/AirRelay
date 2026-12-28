import SwiftUI

/// Real-time voiceprint bar visualizer + stereo dBFS meters driven strictly by actual audio levels.
struct AudioLevelMeterView: View {
    let history: [Float]
    let levelL: Float
    let levelR: Float
    let isActive: Bool

    var body: some View {
        VStack(spacing: 10) {
            voiceprintStrip
            VStack(spacing: 6) {
                channelRow(label: "L", level: levelL)
                channelRow(label: "R", level: levelR)
            }
        }
    }

    private var voiceprintStrip: some View {
        GeometryReader { proxy in
            let barCount = max(history.count, 1)
            let spacing: CGFloat = 3
            let totalSpacing = spacing * CGFloat(barCount - 1)
            let barWidth = max(2, (proxy.size.width - totalSpacing) / CGFloat(barCount))

            HStack(alignment: .center, spacing: spacing) {
                ForEach(Array(history.enumerated()), id: \.offset) { _, sample in
                    let ratio = Self.perceptualRatio(for: sample)
                    let minHeight: CGFloat = 3
                    let barHeight = isActive
                        ? max(minHeight, ratio * (proxy.size.height - 8))
                        : minHeight
                    Capsule()
                        .fill(barColor(for: ratio))
                        .frame(width: barWidth, height: barHeight)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .frame(height: 54)
        .padding(.horizontal, 10)
        .background(
            Color(.tertiarySystemFill).opacity(0.65),
            in: RoundedRectangle(cornerRadius: 12, style: .continuous)
        )
    }

    private func channelRow(label: String, level: Float) -> some View {
        let ratio = Self.perceptualRatio(for: level)
        return HStack(spacing: 8) {
            Text(label)
                .font(.caption2.monospaced().weight(.medium))
                .foregroundStyle(.secondary)
                .frame(width: 12, alignment: .leading)

            GeometryReader { proxy in
                ZStack(alignment: .leading) {
                    Capsule()
                        .fill(Color(.systemFill))

                    Capsule()
                        .fill(
                            LinearGradient(
                                colors: [.green, .cyan, ratio > 0.85 ? .red : .orange],
                                startPoint: .leading,
                                endPoint: .trailing
                            )
                        )
                        .frame(width: max(0, proxy.size.width * ratio))
                        .animation(.linear(duration: 0.08), value: ratio)
                }
            }
            .frame(height: 6)

            Text(Self.dbfsLabel(for: level))
                .font(.caption2.monospacedDigit())
                .foregroundStyle(.secondary)
                .lineLimit(1)
                .minimumScaleFactor(0.85)
                .frame(width: 60, alignment: .trailing)
        }
        .frame(height: 16)
    }

    private func barColor(for ratio: CGFloat) -> Color {
        guard isActive else { return Color.secondary.opacity(0.28) }
        if ratio > 0.86 { return .red }
        if ratio > 0.68 { return .orange }
        return .cyan
    }

    static func perceptualRatio(for linear: Float) -> CGFloat {
        let clamped = max(0, min(linear, 1))
        guard clamped > 0.001 else { return 0 }
        let dbfs = 20.0 * log10(Double(clamped))
        let normalized = (dbfs + 54.0) / 54.0
        return CGFloat(max(0.0, min(1.0, normalized)))
    }

    static func dbfsLabel(for linear: Float) -> String {
        guard linear > 0.0005 else { return "-∞ dB" }
        let db = 20.0 * log10(Double(min(linear, 1.0)))
        return String(format: "%.1f dB", max(-60.0, db))
    }
}

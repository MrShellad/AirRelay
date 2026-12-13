import SwiftUI

/// Native stereo microphone level meter mapped perceptually from linear amplitude.
struct AudioLevelMeterView: View {
    let levelL: Float
    let levelR: Float

    var body: some View {
        VStack(spacing: 6) {
            channelRow(label: "L", level: levelL)
            channelRow(label: "R", level: levelR)
        }
    }

    private func channelRow(label: String, level: Float) -> some View {
        let ratio = Self.perceptualRatio(for: level)
        return HStack(spacing: 8) {
            Text(label)
                .font(.caption2.monospaced())
                .foregroundStyle(.secondary)
                .frame(width: 14, alignment: .leading)

            GeometryReader { proxy in
                ZStack(alignment: .leading) {
                    Capsule()
                        .fill(Color(.systemFill))

                    Capsule()
                        .fill(meterColor(for: ratio))
                        .frame(width: max(0, proxy.size.width * ratio))
                        .animation(.linear(duration: 0.08), value: ratio)
                }
            }
            .frame(height: 8)
        }
    }

    private func meterColor(for ratio: CGFloat) -> Color {
        if ratio > 0.88 {
            return .red
        }
        if ratio > 0.72 {
            return .orange
        }
        return .green
    }

    private static func perceptualRatio(for linear: Float) -> CGFloat {
        let clamped = max(0, min(linear, 1))
        guard clamped > 0.001 else { return 0 }
        let dbfs = 20.0 * log10(Double(clamped))
        let normalized = (dbfs + 54.0) / 54.0
        return CGFloat(max(0.0, min(1.0, normalized)))
    }
}

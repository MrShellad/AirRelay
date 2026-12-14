import UIKit

/// Persistent Apple Taptic Engine feedback adapter for switches, segmented controls,
/// sliders, and primary actions.
///
/// Keeping pre-warmed `UIImpactFeedbackGenerator` / `UISelectionFeedbackGenerator`
/// instances avoids cold-start drops on rapid interactions.
@MainActor
final class HapticFeedbackEngine {
    private let selectionGenerator = UISelectionFeedbackGenerator()
    private let lightImpact = UIImpactFeedbackGenerator(style: .light)
    private let mediumImpact = UIImpactFeedbackGenerator(style: .medium)
    private let rigidImpact = UIImpactFeedbackGenerator(style: .rigid)

    func playSwitchToggle(enabled: Bool) {
        guard enabled else { return }
        rigidImpact.prepare()
        rigidImpact.impactOccurred(intensity: 0.72)
        rigidImpact.prepare()
    }

    func playSegmentedSelection(enabled: Bool) {
        guard enabled else { return }
        selectionGenerator.prepare()
        selectionGenerator.selectionChanged()
        selectionGenerator.prepare()
    }

    /// Plays a discrete tick when a slider crosses a `step` boundary, with a slightly
    /// stronger detent snap when landing on key anchor values (e.g. 0%, 100%, max).
    func playSliderTick(
        enabled: Bool,
        previous: Double,
        current: Double,
        step: Double = 5.0,
        detents: [Double]
    ) {
        guard enabled, step > 0 else { return }
        let prevBucket = Int((previous / step).rounded())
        let currBucket = Int((current / step).rounded())
        guard currBucket != prevBucket else { return }

        let quantized = Double(currBucket) * step
        let isDetent = detents.contains { abs($0 - quantized) < 0.01 }
        if isDetent {
            rigidImpact.prepare()
            rigidImpact.impactOccurred(intensity: 0.8)
            rigidImpact.prepare()
        } else {
            selectionGenerator.prepare()
            selectionGenerator.selectionChanged()
            selectionGenerator.prepare()
        }
    }

    func playImpact(_ style: UIImpactFeedbackGenerator.FeedbackStyle, enabled: Bool) {
        guard enabled else { return }
        let generator: UIImpactFeedbackGenerator
        switch style {
        case .light:
            generator = lightImpact
        case .medium:
            generator = mediumImpact
        case .rigid:
            generator = rigidImpact
        default:
            generator = UIImpactFeedbackGenerator(style: style)
        }
        generator.prepare()
        generator.impactOccurred()
        generator.prepare()
    }
}

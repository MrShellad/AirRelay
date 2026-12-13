import ReplayKit
import SwiftUI

/// Wraps Apple's official `RPSystemBroadcastPickerView` to trigger the system screen-broadcast
/// sheet targeted directly at the embedded `AirRelayBroadcast` ReplayKit Upload Extension.
struct SystemBroadcastPicker: UIViewRepresentable {
    var tintColor: UIColor = .white

    static var preferredExtensionBundleIdentifier: String {
        "\(Bundle.main.bundleIdentifier ?? "com.airrelay.ios").broadcast"
    }

    static var isExtensionInstalled: Bool {
        guard let plugInsURL = Bundle.main.builtInPlugInsURL,
              let contents = try? FileManager.default.contentsOfDirectory(
                at: plugInsURL,
                includingPropertiesForKeys: nil
              ) else {
            return false
        }
        return contents.contains { $0.pathExtension == "appex" }
    }

    func makeUIView(context: Context) -> RPSystemBroadcastPickerView {
        let picker = RPSystemBroadcastPickerView(frame: CGRect(x: 0, y: 0, width: 48, height: 48))
        picker.preferredExtension = Self.preferredExtensionBundleIdentifier
        picker.showsMicrophoneButton = false
        for subview in picker.subviews {
            if let button = subview as? UIButton {
                button.imageView?.tintColor = tintColor
            }
        }
        return picker
    }

    func updateUIView(_ uiView: RPSystemBroadcastPickerView, context: Context) {
        uiView.preferredExtension = Self.preferredExtensionBundleIdentifier
        for subview in uiView.subviews {
            if let button = subview as? UIButton {
                button.imageView?.tintColor = tintColor
            }
        }
    }
}

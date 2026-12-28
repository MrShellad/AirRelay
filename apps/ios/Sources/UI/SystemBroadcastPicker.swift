import ReplayKit
import SwiftUI

/// Holds a weak reference to a mounted hidden `RPSystemBroadcastPickerView` so the coordinator
/// can automatically pop up Apple's official screen-broadcast permission sheet when capture starts.
@MainActor
final class SystemBroadcastTriggerController {
    fileprivate weak var pickerView: RPSystemBroadcastPickerView?

    func triggerBroadcastSheet() {
        guard let pickerView else { return }
        for subview in pickerView.subviews {
            if let button = subview as? UIButton {
                button.sendActions(for: .touchUpInside)
                return
            }
        }
    }
}

/// Invisible 1×1 host mounted in the root window so `SystemBroadcastTriggerController`
/// can trigger the system ReplayKit broadcast sheet from any tab.
struct SystemBroadcastTriggerHost: UIViewRepresentable {
    let controller: SystemBroadcastTriggerController

    func makeUIView(context: Context) -> RPSystemBroadcastPickerView {
        let picker = RPSystemBroadcastPickerView(frame: CGRect(x: 0, y: 0, width: 1, height: 1))
        picker.preferredExtension = SystemBroadcastPicker.preferredExtensionBundleIdentifier
        picker.showsMicrophoneButton = false
        picker.alpha = 0.01
        picker.isUserInteractionEnabled = false
        controller.pickerView = picker
        return picker
    }

    func updateUIView(_ uiView: RPSystemBroadcastPickerView, context: Context) {
        uiView.preferredExtension = SystemBroadcastPicker.preferredExtensionBundleIdentifier
        controller.pickerView = uiView
    }
}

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

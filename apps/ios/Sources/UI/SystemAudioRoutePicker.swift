import AVKit
import SwiftUI

/// Wraps Apple's native `AVRoutePickerView` so users can choose any Bluetooth, AirPods,
/// USB-C DAC, AirPlay, or speaker audio output using the official iOS system route sheet.
struct SystemAudioRoutePicker: UIViewRepresentable {
    var tintColor: UIColor = .systemBlue

    func makeUIView(context: Context) -> AVRoutePickerView {
        let picker = AVRoutePickerView()
        picker.tintColor = tintColor
        picker.activeTintColor = .systemCyan
        picker.prioritizesVideoDevices = false
        return picker
    }

    func updateUIView(_ uiView: AVRoutePickerView, context: Context) {
        uiView.tintColor = tintColor
    }
}

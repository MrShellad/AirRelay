import SwiftUI

/// Fallback manual IP:port pairing form when mDNS/Bonjour multicast is blocked by the router.
struct ManualConnectSheetView: View {
    @Environment(\.dismiss) private var dismiss
    @State private var addressText = ""
    let onSubmit: (String) -> Void

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("例如 192.168.1.10:8899", text: $addressText)
                        .keyboardType(.asciiCapable)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled(true)
                } header: {
                    Text("电脑局域网地址")
                } footer: {
                    Text("可在 Windows 端 AirRelay 的设置或侧栏查看局域网 IP 和端口（默认 8899）。")
                }
            }
            .navigationTitle("手动连接电脑")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("取消") { dismiss() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("发起配对") {
                        onSubmit(addressText)
                    }
                    .disabled(addressText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
        }
    }
}

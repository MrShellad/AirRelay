import SwiftUI

/// Native iOS modal sheet for first-time 6-digit Bluetooth-style numeric comparison pairing.
struct PairingSheetView: View {
    let pairing: IosActivePairing
    let onConfirm: () -> Void
    let onReject: () -> Void

    var body: some View {
        NavigationStack {
            VStack(spacing: 24) {
                Spacer()

                DeviceKindIconView(
                    kind: pairing.resolvedDeviceKind,
                    boxSize: 64,
                    iconSize: 32,
                    cornerRadius: 18,
                    foreground: Color.accentColor,
                    background: Color.accentColor.opacity(0.16)
                )

                VStack(spacing: 8) {
                    Text("核对配对验证码")
                        .font(.title2.bold())
                    Text(localizedUIFormat("请确认 %@ 设备「%@」屏幕上显示了相同的 6 位数字", localizedUIString(pairing.resolvedDeviceKind.displayLabel), pairing.peerName))
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                }

                Text(pairing.codeGrouped)
                    .environment(\.layoutDirection, .leftToRight)
                    .font(.system(size: 42, weight: .bold, design: .monospaced))
                    .tracking(4)
                    .padding(.vertical, 16)
                    .padding(.horizontal, 28)
                    .background(Color(.secondarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: 16))

                VStack(spacing: 6) {
                    Text(statusHint)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                    Text(localizedUIFormat("剩余有效时间：%d 秒", pairing.remainingSeconds))
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(.tertiary)
                }

                Spacer()

                VStack(spacing: 12) {
                    Button {
                        onConfirm()
                    } label: {
                        Text(localizedUIString(pairing.localConfirmed ? "已确认，等待电脑端确认..." : "数字一致，确认配对"))
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.large)
                    .disabled(pairing.localConfirmed)

                    Button(role: .cancel) {
                        onReject()
                    } label: {
                        Text("拒绝并取消")
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.large)
                }
            }
            .padding(24)
            .navigationTitle("设备配对")
            .navigationBarTitleDisplayMode(.inline)
            .interactiveDismissDisabled(true)
        }
    }

    private var statusHint: String {
        switch (pairing.localConfirmed, pairing.remoteConfirmed) {
        case (false, false):
            return localizedUIString("两端均点击确认后才会建立信任关系")
        case (true, false):
            return localizedUIString("本机已确认，等待对端电脑确认...")
        case (false, true):
            return localizedUIString("对端电脑已确认，点击下方按钮完成配对")
        case (true, true):
            return localizedUIString("正在完成配对...")
        }
    }
}

# AirRelay iOS 客户端（FFI + 麦克风推流基础版）

原生 SwiftUI + Apple 硬件适配层，通过 `AirRelayCoreFFI.xcframework`（`crates/relay-ios-ffi`）复用共享 Rust 协议、6 位数字配对状态机、纯 Rust Opus 编码（`mousiki`）和 QUIC 加密传输。

## 模块分层

- `Sources/UI/`：原生 SwiftUI 视图，只展示不可变快照与发送显式操作。
- `Sources/App/AirRelayCoordinator.swift`：应用编排层，管理麦克风权限、100 ms 状态轮询、Bonjour 发现和采集生命周期。
- `Sources/Platform/BonjourDiscoveryService.swift`：使用 Apple 原生 Bonjour（`NetService` / `NetServiceBrowser`）广播与发现 `_airrelay._udp`，避免 iOS 14+ 申请受限 Multicast Networking 权限。
- `Sources/Platform/MicrophoneCaptureService.swift`：使用 `AVAudioSession` + `AVAudioEngine` + `AVAudioConverter` 采集并归一化为 `48 kHz / Stereo / Float32`。
- `Sources/Core/AirRelayCoreBridge.swift`：唯一接触 C-ABI 指针的薄适配层，对接 `crates/relay-ios-ffi/include/airrelay_ios.h`。

## 在 Windows 上云打包（GitHub Actions）

1. 将仓库推送到 GitHub。
2. 打开仓库的 **Actions → Build iOS App → Run workflow**：
   - 无苹果开发者账号：保持默认 `build_mode = unsigned-ipa`，等待约 5–10 分钟后在 Artifact 下载 `AirRelay-ios-unsigned.ipa`，用 Windows 上的 **Sideloadly** / **AltServer** / **SideStore** 侧载到 iPhone。
   - 有苹果开发者账号：在仓库 Secrets 配置 `APPLE_CERT_P12_BASE64`、`APPLE_CERT_PASSWORD`、`APPLE_PROVISIONING_PROFILE_BASE64`、`APPLE_TEAM_ID`（可选 `APPLE_EXPORT_METHOD`），选择 `build_mode = signed-ipa`。
   - 仅检查 Swift + Rust 模拟器编译：选择 `build_mode = simulator-check`。

## 在 macOS 本地构建

```bash
./scripts/build-ios-xcframework.sh device release
cd apps/ios
xcodegen generate --spec project.yml
open AirRelay.xcodeproj
```

# AirRelay Android 客户端（手机 & 平板自适应）

原生 Kotlin + Jetpack Compose + Material 3 WindowSizeClass，通过 `crates/relay-android-ffi`（JNI）与 `crates/relay-mobile-core` 复用共享 Rust 协议、6 位数字配对状态机、纯 Rust Opus 编解码（`mousiki`）和 QUIC/UDP 实时传输。

## 架构分层

- `ui/`：Jetpack Compose 视图与设计 Token（无描边/边框/分割线，统一使用 Phosphor Icons `fill` 矢量资源）。手机端沿用 iPhone 四标签底栏（串流 / 视频 / 设备 / 设置），Android Pad 大屏（`Medium` / `Expanded`）自动切换左侧 `NavigationRail` 与双栏控制台布局。
- `app/AirRelayCoordinator.kt`：应用编排层，管理权限、100 ms 快照轮询、远控信令、NSD 发现、音视频与前台服务生命周期。
- `service/AirRelayForegroundService.kt`：兼容 Android 10–15 的前台服务，按当前激活并授权的能力动态组合 `mediaPlayback` / `microphone` / `camera` / `mediaProjection` 类型，并在通知栏提供一键停止入口。
- `platform/`：原生平台适配器（`NsdDiscoveryService`、`AudioCaptureService`、`AudioPlaybackService`、`VideoHardwareEncoder`、`VideoUdpSender`）。
- `core/AirRelayNative.kt` & `AirRelayCoreBridge.kt`：唯一接触 JNI 句柄的薄桥接层。

## 本地构建（Windows）

1. 交叉编译 Rust JNI `.so`（含 Android 15 16 KB 页对齐；同时包含真机 `arm64-v8a` 与模拟器 `x86_64`）：

```powershell
./scripts/build-android-jni.ps1 -Profile release -Abis arm64-v8a,x86_64
```

2. 构建 Debug APK：

```powershell
cd apps/android
.\gradlew.bat :app:assembleDebug
```

产物路径：`apps/android/app/build/outputs/apk/debug/app-debug.apk`。

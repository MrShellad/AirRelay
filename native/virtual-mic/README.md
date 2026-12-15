# AirRelay Windows 虚拟麦克风驱动（M3 · SysVAD + 共享内存 IPC）

本目录包含 AirRelay Windows 自有虚拟麦克风（`AirRelay Virtual Microphone`）的驱动契约、无锁共享内存消费端以及 WDM/SysVAD 安装描述文件。

## 架构与解耦边界

```text
AirRelay Desktop (Rust 用户态)
  └─ crates/relay-windows/src/virtual_mic.rs (NativeDriverVirtualMicSink)
       ↓  无锁 SPSC 共享内存环 (Global\AirRelayVirtualMicRing, 32832 bytes)
AirRelayVirtualMic.sys (Windows SysVAD WaveRT 驱动)
  └─ native/virtual-mic/driver/RingBufferReader.cpp (ReadBytes 零分配读取)
       ↓  Windows Audio Engine (WASAPI Capture)
第三方软件（OBS / Discord / Teams / Zoom / 腾讯会议 / 游戏语音）
```

- **ABI 单一真相**：`include/airrelay_vmic_ipc.h` 与 `crates/relay-core/src/virtual_mic.rs` 共享完全一致的 64 字节头与 4096 帧（48 kHz 立体声 `f32`）环形缓冲布局。
- **不侵入主进程配对与网络**：驱动只消费 PCM 帧并在欠载时平滑衰减至静音，不承载任何网络、配对或 UI 逻辑。

## 不同分发渠道的驱动策略

AirRelay 在 `relay-core::virtual_mic::VirtualMicBackendKind` 中内建了 3 种后端策略（可在桌面端 **设置 → 音视频 → 虚拟麦克风后端** 实时切换）：

| 渠道 | 建议默认后端 | 说明 |
| --- | --- | --- |
| 开源 / 免签名便携版 | `Auto`（自动回退 VB-Cable） | 若主机未安装自有签名驱动，自动接管已安装的 VB-Audio Virtual Cable / VoiceMeeter |
| 官方签名安装包（EV / WHQL） | `NativeDriver` / `Auto` | 安装包通过 `pnputil` 安装签名后的 `AirRelayVirtualMic.sys`，开箱即现 `AirRelay Virtual Microphone` |

## 本机编译与测试签名步骤（需 Windows 11 WDK）

> ⚠️ AirRelay 桌面端**不会**自动修改系统驱动或开启测试签名。以下操作仅在开发机调试驱动时由开发者手动执行。

1. 安装 **Visual Studio 2022**（C++ 桌面工作负载）+ **Windows 11 WDK**。
2. 克隆微软官方 [Windows-driver-samples (`audio/sysvad`)](https://github.com/microsoft/Windows-driver-samples/tree/main/audio/sysvad)。
3. 将本目录的 `include/airrelay_vmic_ipc.h`、`driver/RingBufferReader.{h,cpp}`、`driver/SysvadAdapter.cpp` 加入 `TabletAudioSample` 工程：
   - 在驱动 `AddDevice`（`PASSIVE_LEVEL`）创建命名节 `\BaseNamedObjects\AirRelayVirtualMicRing`（大小 `AIRRELAY_VMIC_SHM_TOTAL_BYTES`）并调用 `AirRelayVmicInitializeHeader`。
   - 在 `CMiniportWaveRTStream::ReadBytes` 中调用 `AirRelayVmicFillCaptureBuffer`。
4. 使用 `AirRelayVirtualMic.inf` 打包并用测试证书或 EV 证书签名（`signtool` / `inf2cat`）。
5. 开发者测试机启用测试签名后安装：
   ```powershell
   bcdedit /set testsigning on   # 需重启一次
   pnputil /add-driver AirRelayVirtualMic.inf /install
   devgen /add /bus ROOT /hardwareid ROOT\AirRelayVirtualMic
   ```
6. 启动 AirRelay 桌面端，在 **设置 → 音视频 → 虚拟麦克风后端** 中即可看到 `AirRelay 自有驱动 · 已就绪`。

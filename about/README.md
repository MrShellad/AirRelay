# AirRelay 项目介绍与基本信息

**AirRelay** 是一款面向局域网的跨设备实时音视频串流工具，用于在 Windows 电脑与手机（Android / iOS）之间低延迟转发声音和画面。设备在同一局域网内配对与直连，无需注册账号，不经过外部云端中转。

## 基本信息

| 项目 | 说明 |
| --- | --- |
| 当前版本 | `0.1.0` |
| 开源协议 | `MIT OR Apache-2.0`（详见各平台资源许可，图标采用 Phosphor Icons） |
| 核心语言 | Rust（共享协议、会话编排、传输与音视频核心） |
| 通信方式 | 局域网自动发现（mDNS / Bonjour / NSD）或手动/扫码配对，6 位数字配对确认，端到端加密传输 |
| 数据存放 | 仅保存在本机（Windows 默认位于 `%APPDATA%/AirRelay`），不上传用户数据 |

## 核心功能

- **用手机收听电脑声音**：在 Windows 混音台选择系统声音或指定应用音轨，经局域网实时串流至手机或手机连接的耳机播放。
- **把手机当作无线麦克风**：将 Android / iOS 麦克风声音传回 Windows，可在混音台独立调节音量、开启本机监听，或路由至虚拟麦克风供 OBS 与会议软件使用。
- **将手机画面传到电脑**：把手机摄像头或屏幕画面串流到 Windows 桌面端实时预览，并可配合 Windows 虚拟摄像头接入 OBS、直播与会议软件。
- **多轨混音与多路输出**：Windows 端支持多条输入音轨管理、电平显示、降噪处理、多设备输出路由与独立窗口画面预览。

## 界面预览

### Windows 桌面端

![AirRelay Windows 桌面端多轨混音台与输出路径](../screenshot/PC.png)

### 移动端（iOS / iPadOS）

![AirRelay iPad 串流界面，显示音频采集、扬声器与屏幕共享](../screenshot/iPhone.PNG)

## 支持平台与技术栈

| 平台 | 系统要求 | UI 框架 | 核心与适配 |
| --- | --- | --- | --- |
| **Windows** | Windows 11（x64，Build 22000+） | GPUI（Rust 桌面界面） | WASAPI 采集/播放、Media Foundation 硬件解码、虚拟设备 IPC |
| **Android** | Android 10 及以上（手机 / 平板自适应） | Kotlin + Jetpack Compose | JNI 桥接共享 Rust 核心、前台服务、硬件视频编码 |
| **iOS** | iOS 16 及以上 | SwiftUI | C-ABI / XCFramework 桥接共享 Rust 核心、Bonjour、ReplayKit 屏幕广播 |

## 仓库目录结构

```text
AirRelay/
├── about/        项目介绍、基本信息与 Windows 打包说明
├── apps/         各平台客户端源码
│   ├── windows/  Windows 桌面端（GPUI）
│   ├── android/  Android 客户端（Kotlin / Jetpack Compose）
│   └── ios/      iOS 客户端与屏幕广播扩展（SwiftUI）
├── crates/       共享 Rust Workspace（协议、核心领域、传输、Windows 适配与移动端 FFI）
├── native/       Windows 虚拟麦克风驱动契约与虚拟摄像头 COM 媒体源
├── installer/    Windows MSI 安装包配置（WiX）
├── screenshot/   界面预览截图
├── scripts/      各平台构建与打包脚本
└── site/         项目介绍官网源码（Astro）
```

## 快速指南与平台文档

- **快速上手与多语言说明**：[简体中文](../README.md) · [English](../README.en.md) · [日本語](../README.ja.md)
- **Windows 安装与打包**：[Windows 打包与使用说明](windows-packaging.md)
- **Android 构建与说明**：[Android 客户端文档](../apps/android/README.md)
- **iOS 构建与说明**：[iOS 客户端文档](../apps/ios/README.md)
- **Windows 虚拟设备**：[虚拟麦克风说明](../native/virtual-mic/README.md) · [虚拟摄像头说明](../native/virtual-camera/README.md)

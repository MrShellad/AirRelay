# AirRelay

跨设备实时音视频转发工具。当前实现范围为 **Windows 桌面端基础框架**：Rust workspace、协议和会话状态 crate，以及 GPUI 窗口、设备侧栏和设备卡片。音频采集、设备发现、网络连接和 Android 客户端尚未接入；默认界面显示设备空态，不会显示虚假的设备或性能指标。

## 开发

```powershell
cargo run -p airrelay-desktop
```

调试构建中可显式开启设备卡片的界面预览；示例设备有醒目的预览标识，不代表实际发现结果：

```powershell
$env:AIRRELAY_UI_PREVIEW = '1'
cargo run -p airrelay-desktop
Remove-Item Env:AIRRELAY_UI_PREVIEW
```

需要 Windows 11、Rust stable 与 MSVC 工具链。桌面 UI 当前固定到 Zed GPUI 的发布快照 `gpui-pre 0.3.12` 与 `gpui-pre-platform 0.3.12`（Rust 导出名仍为 `gpui` / `gpui_platform`）。官方 `gpui 0.3.0` 在本机 Rust 1.96 上因依赖中的不稳定 API 无法编译，待上游或工具链兼容后再切换。首次构建需要下载依赖；完成后可使用 Cargo 离线模式。

核心 crate 可独立验证：

```powershell
cargo test -p relay-protocol -p relay-core
```

## Windows 打包

在 Windows 11 的 MSVC 开发环境中运行 `./scripts/build-msi.ps1`，生成可安装的 x64 MSI；运行 `./scripts/build-portable.ps1`，生成免安装的 x64 EXE。双击启动请使用 `scripts/build-portable.cmd`，它会保留结果窗口。免安装构建日志保存在 `dist/build-portable.log`。两个脚本都使用带锁定依赖的 Release 构建，输出到 `dist/`。MSI 首次运行会从 NuGet 恢复仓库固定版本的 WiX 工具。使用方法和验证步骤见 [Windows 打包说明](docs/windows-msi.md)。

设计和编码约定见 [docs](docs/README.md)。**解耦边界**：GPUI 只展示状态和发送命令；核心不依赖 UI、系统 API 或网络实现；平台适配器在外层实现核心端口。

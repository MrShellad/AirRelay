# Windows 打包与使用说明

AirRelay Windows 桌面端支持构建两种分发形式：

- **免安装便携版 EXE**：单文件直接运行，无需安装器。
- **MSI 安装包**：使用 WiX 7 构建 x64 全机器安装程序（配置位于 `installer/AirRelay.wxs`，WiX 版本固定在 `.config/dotnet-tools.json`）。

## 环境准备

在 Windows 11 上准备：

- Rust stable 与 `x86_64-pc-windows-msvc` 目标
- MSVC 构建工具（Visual Studio Build Tools）
- 仅构建 MSI 时需要：.NET SDK 6 或更新版本

## 构建免安装便携版 EXE

从仓库根目录运行：

```powershell
./scripts/build-portable.ps1
```

常用参数：

- `-OutputDir <dir>`：指定输出目录，默认为 `dist`（例如 `-OutputDir output`）。
- `-SkipCargoBuild`：已从当前源码完成 Release 编译时跳过 `cargo build`。

产物说明：

- 输出 `<OutputDir>/AirRelay-<version>-x64-portable.exe` 与 `Phosphor-LICENSE.txt`（分发 EXE 时请一并提供该许可文件）。
- 日志写入 `<OutputDir>/build-portable.log`。
- 也可直接双击 `scripts/build-portable.cmd` 启动打包并在结束后保留窗口。
- 便携版不创建系统安装项；配置与配对记录保存在当前用户的 `%APPDATA%/AirRelay`。若在应用内开启了开机自启，移动或删除 EXE 前请先关闭该选项。

## 构建 MSI 安装包

首次使用 WiX 7 前，需先阅读并接受其 [OSMF EULA](https://docs.firegiant.com/wix/osmf/)，然后在仓库根目录执行：

```powershell
dotnet tool run wix -- eula accept wix7
```

随后运行打包脚本：

```powershell
./scripts/build-msi.ps1
```

脚本会依次执行 `--locked` Release 构建、`dotnet tool restore`、WiX 打包与 MSI 校验，输出 `dist/AirRelay-<version>-x64.msi`。可选开关：`-SkipCargoBuild`、`-SkipToolRestore`、`-SkipMsiValidation`。

## 安装、升级与卸载说明

- 版本号来自仓库根 `Cargo.toml`（或 `apps/windows/Cargo.toml`）的三段语义化版本；每次发布新版本都应递增版本号。
- 安装或升级前，请先从系统托盘菜单退出正在运行的 AirRelay，避免文件占用。
- MSI 会将程序安装到 `Program Files/AirRelay` 并创建开始菜单入口；用户数据保存在 `%APPDATA%/AirRelay`，升级与常规卸载均会保留。
- 安装包和便携版仅包含 AirRelay 桌面端本体；如需在 OBS 或会议软件中使用虚拟麦克风或虚拟摄像头，请分别参阅 [虚拟麦克风说明](../native/virtual-mic/README.md) 与 [虚拟摄像头说明](../native/virtual-camera/README.md)。

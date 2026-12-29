# Windows 打包与使用说明

AirRelay Windows 桌面端支持构建三种分发形式：

- **免安装便携版 EXE**：单文件直接运行，无需安装器。
- **MSIX 安装包（Microsoft Store / 侧载）**：使用 Windows SDK `makeappx.exe` 打包（清单与图标位于 `installer/msix/`），支持本地打包与 GitHub Actions 手动云构建。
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

## 构建 MSIX 安装包（Microsoft Store / 侧载）

### GitHub Actions 手动打包

仓库提供仅支持手动触发的 `.github/workflows/windows-msix.yml`（**Actions → Build Windows MSIX → Run workflow**，不会随代码推送自动运行）：

- `store-unsigned`（默认）：生成未签名 `.msix`，直接上传至 Microsoft Partner Center 后由微软商店自动签名。
- `sideload-self-signed`：使用匹配商店 Publisher 的临时自签名证书签名，同时产出 `.msix` 与 `.cer` 供 Windows 11 本机侧载测试。
- `signed`：使用仓库 Secrets（`WINDOWS_PFX_BASE64`、`WINDOWS_PFX_PASSWORD`，可选 `WINDOWS_TIMESTAMP_URL`）进行正式签名。

### 本地构建

在安装了 Windows 10/11 SDK 的电脑上运行：

```powershell
./scripts/build-msix.ps1
```

可选参数：`-OutputDir <dir>`、`-Version <X.Y.Z[.W]>`、`-SigningMode store-unsigned|sideload-self-signed|signed`、`-SkipCargoBuild`。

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

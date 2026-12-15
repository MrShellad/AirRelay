# Windows 打包与升级

仓库使用 WiX 7.0.1 构建 x64、全机器范围的 AirRelay 桌面安装包。WiX 版本固定在 `.config/dotnet-tools.json`；MSI 源码位于 `installer/AirRelay.wxs`。

## 构建

在 Windows 11 上准备 Rust stable、`x86_64-pc-windows-msvc` 目标、MSVC 构建工具与 .NET SDK 6 或更新版本。从仓库根目录运行：

```powershell
./scripts/build-msi.ps1
```

脚本依次执行带锁定依赖的 Release 构建、`dotnet tool restore`、WiX 打包和 MSI 内部一致性验证。输出为 `dist/AirRelay-<version>-x64.msi`。若已构建 Release EXE，可使用 `./scripts/build-msi.ps1 -SkipCargoBuild`；离线且已恢复 WiX 时可再加 `-SkipToolRestore`。仅当当前环境无法访问 Windows Installer 服务、且会在另一台机器补做校验时，使用 `-SkipMsiValidation`。

**首次使用 WiX 7 前需要由使用者阅读并接受其 [OSMF EULA](https://docs.firegiant.com/wix/osmf/)**。仓库和脚本不会代替使用者接受。使用者接受后，可在仓库根目录执行 `dotnet tool run wix -- eula accept wix7`，再运行打包脚本。WiX 7 对未接受协议的构建返回 `WIX7015`。

版本从 `apps/windows/Cargo.toml` 的 `version` 读取，必须是三段数字。每次发布更新都应提高该版本；Windows Installer 不把同一三段版本的重新打包当作正常升级。构建出的 MSI 内嵌压缩 CAB，应作为一个完整文件分发，不需要旁置 EXE。使用 `-SkipCargoBuild` 前须确认该 EXE 是从当前源码和当前版本构建的。

## 免安装 EXE

免安装 EXE 使用同一 x64 Release 构建，无需 WiX：

```powershell
./scripts/build-portable.ps1
```

输出为 `dist/AirRelay-<version>-x64-portable.exe`，并在 `dist/` 放置 `Phosphor-LICENSE.txt`。分发 EXE 时请一同提供该许可文件。已从当前源码构建 Release EXE 时可加 `-SkipCargoBuild`。该 EXE 可直接运行，不创建安装项；设置和配对记录仍保存在用户的 `%APPDATA%/AirRelay`。开机自启若在应用中启用，会引用当前 EXE 路径，移动或删除 EXE 前应在应用中关闭该设置。

从文件管理器双击打包入口时使用 `scripts/build-portable.cmd`；它会在结束后保留窗口。直接运行 PowerShell 脚本或使用该入口都会将构建输出写入 `dist/build-portable.log`，失败时可从这里查看错误。

## 安装、卸载与升级约定

- MSI 将 `AirRelay.exe` 与 Phosphor 图标许可文件安装在 `Program Files/AirRelay`，创建开始菜单入口，并由 Windows“已安装的应用”提供卸载。
- `Package/@Id` 固定为 `AirRelay.Desktop`。更高版本的 MSI 会替换此产品系列的旧版本；降级被阻止。不要在后续版本中修改这个 Id，否则 Windows 会把它当作另一款产品。
- 安装前请从 AirRelay 托盘菜单选择“退出”，避免正在运行的 EXE 阻碍文件替换。升级时同样先退出。
- 安装器只管理自己安装的文件和快捷方式。`%APPDATA%/AirRelay` 中的设置、配对记录和诊断数据是用户数据，升级与普通卸载均保留，便于重新安装。若需彻底清除，可在卸载后由对应 Windows 用户手动删除该目录。
- 开机自启是应用自行写入当前用户的 `HKCU/.../Run/AirRelay`，并非 MSI 创建的资源。普通卸载前先在应用设置中关闭开机自启；否则该用户的启动项可能残留。MSI 升级时安装目录和 EXE 名称保持稳定，已有启动项仍指向新程序。
- MSI 不安装虚拟麦克风或虚拟摄像头驱动，也不修改第三方虚拟音频设备。

## 本机验收

在测试机或虚拟机上完成以下检查，不要只验证 MSI 能编译：

1. 安装 MSI，确认开始菜单入口能启动程序，且“已安装的应用”中有 AirRelay。
2. 设置应用偏好及配对记录，退出托盘程序。安装一个更高版本的 MSI，确认旧版本被替换、设置与配对记录仍可读取。
3. 尝试安装较低版本，确认安装器阻止降级。
4. 从“已安装的应用”卸载，确认 EXE、许可文件和开始菜单入口消失；用户数据保留。
5. 在干净的 Windows 11 环境重复安装与启动，确认运行时依赖完整。发布前对最终 MSI 做代码签名并验证签名。

静默安装和卸载可分别使用 `msiexec /i <path-to-msi> /qn /L*v <log-path>` 与 `msiexec /x <path-to-msi> /qn /L*v <log-path>`；运行前确认目标路径和版本。

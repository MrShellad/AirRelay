@echo off
chcp 65001 >nul
setlocal EnableExtensions

if "%~1"=="--instance" goto :run_instance

cd /d "%~dp0.."

echo ==================================================
echo   AirRelay 同机双窗口测试启动脚本
echo ==================================================
echo.
echo [1/3] 正在编译 airrelay-desktop ...
cargo build -p airrelay-desktop
if errorlevel 1 (
    echo.
    echo [错误] 编译失败，退出码: %errorlevel%
    pause
    exit /b %errorlevel%
)

set "EXE=%CD%\target\debug\airrelay-desktop.exe"
if not exist "%EXE%" (
    echo [错误] 未找到可执行文件: "%EXE%"
    pause
    exit /b 1
)

echo.
echo [2/3] 正在启动窗口 1（独立数据目录与日志终端）...
start "AirRelay 窗口 1 日志" cmd /k ""%~f0" --instance 1 "%EXE%""

timeout /t 1 /nobreak >nul

echo [3/3] 正在启动窗口 2（独立数据目录与日志终端）...
start "AirRelay 窗口 2 日志" cmd /k ""%~f0" --instance 2 "%EXE%""

echo.
echo 两个实例均已启动（各自持久化目录位于 %TEMP%\AirRelay-DualTest\Win1 与 Win2）。
echo 本启动终端及两个实例的日志终端均不会自动关闭。
pause
exit /b 0

:run_instance
set "INST_ID=%~2"
set "INST_EXE=%~3"
set "RUST_BACKTRACE=1"
set "AIRRELAY_DATA_DIR=%TEMP%\AirRelay-DualTest\Win%INST_ID%"
set "AIRRELAY_DEVICE_NAME=AirRelay 窗口 %INST_ID%"
echo [AirRelay 窗口 %INST_ID%] 数据目录: "%AIRRELAY_DATA_DIR%"
echo [AirRelay 窗口 %INST_ID%] 启动程序: "%INST_EXE%"
echo.
"%INST_EXE%"
set "EXIT_CODE=%errorlevel%"
echo.
echo [AirRelay 窗口 %INST_ID%] 进程已退出，退出码: %EXIT_CODE%
exit /b %EXIT_CODE%

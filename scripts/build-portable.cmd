@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0build-portable.ps1" %*
set "buildExit=%ERRORLEVEL%"
echo.
echo Build log: "%~dp0..\dist\build-portable.log"
pause
exit /b %buildExit%

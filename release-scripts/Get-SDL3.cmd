@echo off
rem Downloads SDL3 3.4.20 (controller support) and puts SDL3.dll beside the exe.
rem Usage: Get-SDL3.cmd ["folder of vodka.exe or larp.exe"]   (asked for when left out)
if "%~1"=="" (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components SDL3
) else (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components SDL3 -Destination "%~1"
)
echo.
pause

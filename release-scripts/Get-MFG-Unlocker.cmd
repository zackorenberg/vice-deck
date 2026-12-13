@echo off
rem Downloads Universal MFG-Unlocker 1.7.3 into mfg\ beside the exe.
rem Usage: Get-MFG-Unlocker.cmd ["folder of vodka.exe or larp.exe"]   (asked for when left out)
if "%~1"=="" (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components MFG
) else (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components MFG -Destination "%~1"
)
echo.
pause

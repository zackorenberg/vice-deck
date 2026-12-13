@echo off
rem Downloads AMD FidelityFX SDK 2.4.0 into fsr\ beside the exe.
rem Usage: Get-FSR.cmd ["folder of vodka.exe or larp.exe"]   (asked for when left out)
if "%~1"=="" (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components FSR
) else (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components FSR -Destination "%~1"
)
echo.
pause

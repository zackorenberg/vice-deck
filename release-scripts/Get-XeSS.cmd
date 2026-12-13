@echo off
rem Downloads Intel XeSS SDK 3.0.2 into xess\ beside the exe (VODKA).
rem Usage: Get-XeSS.cmd ["folder of vodka.exe or larp.exe"]   (asked for when left out)
if "%~1"=="" (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components XeSS
) else (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components XeSS -Destination "%~1"
)
echo.
pause

@echo off
rem Downloads NVIDIA Streamline 2.14.16 (DLSS Frame Generation, Reflex) into streamline\ beside the exe.
rem Usage: Get-Streamline.cmd ["folder of vodka.exe or larp.exe"]   (asked for when left out)
if "%~1"=="" (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components Streamline
) else (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components Streamline -Destination "%~1"
)
echo.
pause

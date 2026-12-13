@echo off
rem Downloads NVIDIA DLSS 310.9.16 and Ray Reconstruction into dlss\ beside the exe.
rem Usage: Get-DLSS.cmd ["folder of vodka.exe or larp.exe"]   (asked for when left out)
if "%~1"=="" (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components DLSS,DLSSRR
) else (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components DLSS,DLSSRR -Destination "%~1"
)
echo.
pause

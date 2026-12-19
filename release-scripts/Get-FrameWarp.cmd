@echo off
rem Downloads NVIDIA Reflex 2 Frame Warp 310.7 (nvngx_latewarp.dll, NVIDIA-signed) into dlss\ beside the exe, or into the folder given second.
rem Usage: Get-FrameWarp.cmd ["folder of vodka.exe"] ["folder to put it in"]   (the first is asked for when left out)
if "%~1"=="" (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components FrameWarp
) else if "%~2"=="" (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components FrameWarp -Destination "%~1"
) else (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components FrameWarp -Destination "%~1" -Into "%~2"
)
echo.
pause

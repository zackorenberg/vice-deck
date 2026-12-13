@echo off
rem Downloads the Agility SDK, DLSS, Streamline and SDL3 into the install folder, checking each file's SHA-256.
rem Usage: Get-Recommended.cmd ["folder of vodka.exe or larp.exe"]   (asked for when left out)
if "%~1"=="" (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components D3D12,DLSS,Streamline,SDL3
) else (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components D3D12,DLSS,Streamline,SDL3 -Destination "%~1"
)
echo.
pause

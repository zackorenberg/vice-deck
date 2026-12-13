@echo off
rem Downloads Microsoft's Direct3D 12 Agility SDK 1.620.2 (required) into D3D12\ beside the exe.
rem Usage: Get-D3D12.cmd ["folder of vodka.exe or larp.exe"]   (asked for when left out)
if "%~1"=="" (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components D3D12
) else (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components D3D12 -Destination "%~1"
)
echo.
pause

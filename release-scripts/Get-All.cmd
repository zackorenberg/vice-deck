@echo off
rem Downloads every runtime the layers can use (Agility SDK, DLSS, DLSS Ray Reconstruction, Streamline, MFG-Unlocker, FSR, XeSS, SDL3).
rem Usage: Get-All.cmd ["folder of vodka.exe or larp.exe"]   (asked for when left out)
if "%~1"=="" (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components D3D12,DLSS,DLSSRR,Streamline,MFG,FSR,XeSS,SDL3
) else (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components D3D12,DLSS,DLSSRR,Streamline,MFG,FSR,XeSS,SDL3 -Destination "%~1"
)
echo.
pause

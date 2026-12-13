@echo off
rem Shows which runtime files an install has and which are missing. Downloads nothing.
if "%~1"=="" (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components D3D12,DLSS,DLSSRR,Streamline,MFG,FSR,XeSS,SDL3 -List
) else (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components D3D12,DLSS,DLSSRR,Streamline,MFG,FSR,XeSS,SDL3 -List -Destination "%~1"
)
echo.
pause

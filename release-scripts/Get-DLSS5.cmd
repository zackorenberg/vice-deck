@echo off
rem DLSS 5 (experimental): downloads NVIDIA DLSS 310.9.16, ReShade with add-on support, RenoDX's
rem DLSS 5 add-on and the DLSS 5 model for this PC's card into dlss5\ beside the exe.
rem The normal dlss\ and streamline\ folders are left as they are.
rem Usage: Get-DLSS5.cmd ["folder of vodka.exe or larp.exe"] [RTX50 ^| RTX20-40]   (card found by itself when left out)
set "PL_GPU=Auto"
if not "%~2"=="" set "PL_GPU=%~2"
if "%~1"=="" (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components DLSS5 -Gpu %PL_GPU%
) else (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components DLSS5 -Gpu %PL_GPU% -Destination "%~1"
)
echo.
pause

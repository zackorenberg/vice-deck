@echo off
rem DLSS 5 (experimental): downloads NVIDIA DLSS 310.9.16, ReShade with add-on support, RenoDX's
rem DLSS 5 add-on and the DLSS 5 model for this PC's card into dlss5\ beside the exe (or the layer's own DLSS 5 folder).
rem The normal dlss\ and streamline\ folders are left as they are.
rem Usage: Get-DLSS5.cmd ["folder of vodka.exe or larp.exe"] [Auto ^| RTX50 ^| RTX20-40] ["DLSS 5 folder"]   (card found by itself when left out)
set "PL_GPU=Auto"
if not "%~2"=="" set "PL_GPU=%~2"
if "%~1"=="" (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components DLSS5 -Gpu %PL_GPU%
) else if "%~3"=="" (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components DLSS5 -Gpu %PL_GPU% -Destination "%~1"
) else (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components DLSS5 -Gpu %PL_GPU% -Destination "%~1" -Dlss5Dir "%~3"
)
echo.
pause

@echo off
rem Downloads shared libraries into Vice Deck's libraries (Tools, Shared libraries), checking each file's SHA-256.
rem Usage: Get-Library.cmd "component,component" "where the libraries are"   (Vice Deck fills these in)
if "%~2"=="" (
  echo Usage: Get-Library.cmd "DLSS,DLSSRR" "D:\Vice Deck\libraries"
) else (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0get-runtimes.ps1" -Components "%~1" -Libraries "%~2"
)
echo.
pause

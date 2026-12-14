@echo off
rem Save manager for larp (keeps every save, swaps them into the game's 15 slots). See README.txt.
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0saves.ps1" menu

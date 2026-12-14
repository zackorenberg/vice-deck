@echo off
rem larp save manager (window). See README.txt. Needs Python 3.11+ from python.org.
rem Uses pyw / pythonw so no console window stays open; falls back to python.
where pyw >nul 2>nul
if not errorlevel 1 (
  start "" pyw -3 "%~dp0savemgr.py" gui
  exit /b 0
)
where pythonw >nul 2>nul
if not errorlevel 1 (
  start "" pythonw "%~dp0savemgr.py" gui
  exit /b 0
)
python "%~dp0savemgr.py" gui
if errorlevel 1 pause

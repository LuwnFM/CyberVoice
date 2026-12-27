@echo off
cd /d "%~dp0"
powershell.exe -NoProfile -File "%~dp0setup.ps1" %*
if errorlevel 1 echo Setup did not complete. See README.md.
pause

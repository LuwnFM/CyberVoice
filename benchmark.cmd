@echo off
rem CyberVoice hardware benchmark. See scripts\benchmark.ps1 for details.
setlocal
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\benchmark.ps1" %*
set "status=%errorlevel%"
if not "%status%"=="0" echo Benchmark did not complete. See the messages above.
exit /b %status%

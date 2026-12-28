@echo off
setlocal
cd /d "%~dp0"
if not exist "bench.exe" (
  echo Download the Windows artifact including bench.exe.
  exit /b 2
)
bench.exe %*
if errorlevel 1 (
  echo Benchmark failed. Check models and run setup.cmd.
  exit /b 1
)
if /i "%~1"=="--check" exit /b 0
if /i "%~1"=="--voices" exit /b 0
echo Saved benchmark-results.md and benchmark-results.json

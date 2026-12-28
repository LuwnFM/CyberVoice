#Requires -Version 5.1
<#
.SYNOPSIS
  CyberVoice hardware benchmark for RTX 4060 Ti 8 GB + Ryzen 5 3600.

.DESCRIPTION
  Replays tests/corpus.json through the local models, measures per-stage
  latency, RAM and VRAM, and writes docs/benchmark-results.md plus a JSON file.
  Nothing is invented: every number comes from a measurement. If a measurement
  is unavailable the field is reported as NOT MEASURED.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File scripts\benchmark.ps1 -Repetitions 5
#>
param(
  [int]$Repetitions = 5,
  [string]$OutDir = 'docs'
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

function Info($text) { Write-Host "[benchmark] $text" }

# --- hardware ---------------------------------------------------------------
$cpu = (Get-CimInstance Win32_Processor | Select-Object -First 1).Name
$ram = [math]::Round((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1GB, 1)
$gpu = 'not detected'
$gpuTotal = 'n/a'
$smi = Get-Command nvidia-smi -ErrorAction SilentlyContinue
if ($smi) {
  $q = & nvidia-smi --query-gpu=name,memory.total --format=csv,noheader 2>$null
  if ($LASTEXITCODE -eq 0 -and $q) {
    $parts = $q -split ','
    $gpu = $parts[0].Trim()
    $gpuTotal = $parts[1].Trim()
  }
}
Info "CPU: $cpu"
Info "RAM: $ram GB"
Info "GPU: $gpu ($gpuTotal)"

# --- models -----------------------------------------------------------------
$models = @(
  'models\translation.gguf',
  'models\kokoro-int8-en-v0_19\model.int8.onnx',
  'models\sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8\encoder.int8.onnx'
)
foreach ($m in $models) {
  if (-not (Test-Path $m)) { throw "Missing $m. Run setup.cmd first." }
}
Info 'Models: OK'

$cargo = Get-Command cargo -ErrorAction SilentlyContinue
if (-not $cargo) {
  Info 'BLOCKED: Rust toolchain (cargo) is not installed.'
  Info 'Install Rust stable MSVC x64, then rerun this script.'
  exit 3
}

# --- VRAM sampling ----------------------------------------------------------
function Get-VramTotal {
  if (-not $smi) { return $null }
  $line = & nvidia-smi --query-gpu=memory.used --format=csv,noheader,nounits 2>$null
  if ($LASTEXITCODE -ne 0) { return $null }
  return [long]($line | Select-Object -First 1)
}
function Get-VramProcess {
  if (-not $smi) { return $null }
  $line = & nvidia-smi --query-compute-apps=pid,used_memory --format=csv,noheader,nounits 2>$null
  if ($LASTEXITCODE -ne 0) { return $null }
  return $line
}

$vramBefore = Get-VramTotal
Info ("VRAM used before: {0} MiB" -f $(if ($null -ne $vramBefore) { $vramBefore } else { 'NOT MEASURED' }))

# --- build ------------------------------------------------------------------
$env:LLAMA_STATIC_CRT = '1'
$env:CMAKE_MSVC_RUNTIME_LIBRARY = 'MultiThreaded'
$env:_CL_ = '/MT'
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = '-C target-feature=+crt-static'
$env:CARGO_PROFILE_RELEASE_DEBUG = '0'

Info "Building the benchmark example ($Repetitions repetitions)..."
& cargo build --release --locked --manifest-path src-tauri/Cargo.toml --example bench
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }

# --- run with sampling ------------------------------------------------------
$raw = Join-Path $OutDir 'benchmark-raw.txt'
$err = Join-Path $OutDir 'benchmark-err.txt'
$exe = Join-Path $root 'src-tauri\target\release\examples\bench.exe'
$p = Start-Process -FilePath $exe -ArgumentList "$Repetitions" -NoNewWindow -PassThru `
      -RedirectStandardOutput $raw -RedirectStandardError $err
$peakRam = 0
$vramPeak = $vramBefore
while (-not $p.HasExited) {
  $p.Refresh()
  if ($p.WorkingSet64 -gt $peakRam) { $peakRam = $p.WorkingSet64 }
  $v = Get-VramTotal
  if ($null -ne $v -and $v -gt $vramPeak) { $vramPeak = $v }
  Start-Sleep -Milliseconds 250
}
if ($p.ExitCode -ne 0) {
  Get-Content $err | Select-Object -Last 10 | ForEach-Object { Info $_ }
  throw "bench failed with exit code $($p.ExitCode)"
}
$vramAfter = Get-VramTotal
$computeApps = Get-VramProcess

# --- aggregate --------------------------------------------------------------
$rows = Get-Content $raw | Where-Object { $_ -match '^\d+\t\d+\t\d+\t\d+\t\d+\t(true|false)$' } |
  ForEach-Object {
    $f = $_ -split "`t"
    [pscustomobject]@{
      case     = [int]$f[0]
      rep      = [int]$f[1]
      mt       = [long]$f[2]
      tts      = [long]$f[3]
      first    = [long]$f[4]
      cached   = ($f[5] -eq 'true')
    }
  }
if (-not $rows) { throw 'No benchmark rows were produced.' }

$corpus = Get-Content tests\corpus.json -Raw -Encoding utf8 | ConvertFrom-Json
$backend = (Get-Content $err | Select-String -Pattern '^backend\t').Line -replace '^backend\t', ''
if (-not $backend) { $backend = 'CPU' }
$warmup = (Get-Content $err | Select-String -Pattern '^warmup_ms\t').Line -replace '^warmup_ms\t', ''

function Stats($values) {
  $sorted = $values | Sort-Object
  $n = $sorted.Count
  $median = if ($n -gt 0) { $sorted[[int][math]::Floor(($n - 1) / 2)] } else { 0 }
  $p95 = if ($n -gt 0) { $sorted[[int][math]::Min($n - 1, [int][math]::Round(($n - 1) * 0.95)) ] } else { 0 }
  return [pscustomobject]@{
    min = if ($n) { $sorted[0] } else { 0 }
    median = $median
    p95 = $p95
    max = if ($n) { $sorted[$n - 1] } else { 0 }
  }
}

$report = foreach ($i in 0..($corpus.Count - 1)) {
  $set = @($rows | Where-Object case -eq $i)
  if (-not $set) { continue }
  [pscustomobject]@{
    ru = $corpus[$i].ru
    terms = ($corpus[$i].terms -join ', ')
    mt = Stats @($set.mt)
    tts = Stats @($set.tts)
    first = Stats @($set.first)
    cached = (@($set | Where-Object { -not $_.cached }).Count -eq 0)
  }
}

$peakRamMb = [math]::Round($peakRam / 1MB)
$json = [pscustomobject]@{
  date = (Get-Date -Format 'yyyy-MM-dd HH:mm')
  cpu = $cpu
  ram_gb = $ram
  gpu = $gpu
  gpu_total = $gpuTotal
  backend = $backend
  warmup_ms = $warmup
  repetitions = $Repetitions
  peak_ram_mb = $peakRamMb
  vram_before_mib = $vramBefore
  vram_peak_mib = $vramPeak
  vram_after_mib = $vramAfter
  vram_compute_apps = $computeApps
  cases = $report
} | ConvertTo-Json -Depth 6
$json | Set-Content -Path (Join-Path $OutDir 'benchmark-results.json') -Encoding utf8

$lines = @()
$lines += '# CyberVoice hardware benchmark'
$lines += ''
$lines += "- Date: $((Get-Date -Format 'yyyy-MM-dd HH:mm'))"
$lines += "- CPU: $cpu · RAM: $ram GB"
$lines += "- GPU: $gpu ($gpuTotal) · backend: **$backend**"
$lines += "- Repetitions: $Repetitions · warm-up: $warmup ms"
$lines += "- Peak RAM (bench process): $peakRamMb MiB"
$lines += "- VRAM total used before/peak/after: $vramBefore / $vramPeak / $vramAfter MiB (system-wide, not per process)"
$lines += "- VRAM compute apps: $(if ($computeApps) { $computeApps -join '; ' } else { 'NOT MEASURED' })"
$lines += ''
$lines += '| Phrase | Terms | MT median | MT P95 | TTS median | First PCM median | First PCM P95 |'
$lines += '|---|---|---:|---:|---:|---:|---:|'
foreach ($r in $report) {
  $lines += "| $($r.ru) | $($r.terms) | $($r.mt.median) | $($r.mt.p95) | $($r.tts.median) | $($r.first.median) | $($r.first.p95) |"
}
$lines += ''
$lines += 'All values are milliseconds measured by the `bench` example. `First PCM` is the'
$lines += 'time from the start of synthesis to the first non-silent sample; no audio device is'
$lines += 'opened, so driver and WASAPI latency are not included.'
$lines | Set-Content -Path (Join-Path $OutDir 'benchmark-results.md') -Encoding utf8

Info "Wrote $OutDir\benchmark-results.md and benchmark-results.json"
Info "Backend: $backend · Peak RAM: $peakRamMb MiB · VRAM peak: $vramPeak MiB"

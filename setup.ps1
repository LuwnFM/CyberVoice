# Run as a regular user next to cybervoice.exe. No drivers, admin rights or writes outside this directory.
param([switch]$TextOnly)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
Set-Location -LiteralPath $PSScriptRoot
$models = Join-Path $PSScriptRoot 'models'
[void][IO.Directory]::CreateDirectory($models)
$stage = Join-Path $PSScriptRoot ('.setup-' + [guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($stage)
function Get-VerifiedFile($url, $name, $sha) {
    $out = Join-Path $stage $name
    Write-Host "Downloading $name"
    curl.exe --fail --location --retry 3 --output $out $url
    if ($LASTEXITCODE -ne 0) { throw "Download failed: $name" }
    if ((Get-FileHash -LiteralPath $out -Algorithm SHA256).Hash -ne $sha) { throw "Checksum mismatch: $name" }
    return $out
}
function Install-SpeechModel($tag, $name, $sha, $files) {
    $dest = Join-Path $models $name
    if (Test-Path -LiteralPath $dest) {
        foreach ($file in $files) {
            if (!(Test-Path -LiteralPath (Join-Path $dest $file))) { throw "Incomplete $dest. Move it aside and retry." }
        }
        Write-Host "Using installed $name"
        return
    }
    $archive = Get-VerifiedFile "https://github.com/k2-fsa/sherpa-onnx/releases/download/$tag/$name.tar.bz2" "$name.tar.bz2" $sha
    tar.exe -xf $archive -C $stage
    if ($LASTEXITCODE -ne 0) { throw "Cannot unpack $name" }
    foreach ($file in $files) {
        if (!(Test-Path -LiteralPath (Join-Path $stage "$name/$file"))) { throw "Missing $file" }
    }
    Move-Item -LiteralPath (Join-Path $stage $name) -Destination $dest
}
try {
    if (!(Test-Path -LiteralPath 'runtime')) {
        $bin = Get-VerifiedFile 'https://github.com/ggml-org/llama.cpp/releases/download/b13735/llama-b13735-bin-win-cpu-x64.zip' 'llama.zip' '00c6c040dd4937e81dd1a0c9960a2e7c26d6b72eb80c0c69d4c42e1f679c21fc'
        Expand-Archive -LiteralPath $bin -DestinationPath "$stage/runtime"
        if (!(Test-Path -LiteralPath "$stage/runtime/llama-server.exe")) { throw 'Missing llama-server.exe' }
        Move-Item -LiteralPath "$stage/runtime" -Destination 'runtime'
    }
    if (!(Test-Path -LiteralPath 'runtime/llama-server.exe')) { throw 'Move incomplete runtime aside and retry.' }
    $hash = '03e246991a57d31fe01ac203331e032eabd327ffd0098e570411b811f6119af8'
    $gguf = Join-Path $models 'translation.gguf'
    if (!(Test-Path -LiteralPath $gguf)) {
        $weights = Get-VerifiedFile 'https://huggingface.co/tencent/Hy-MT3-1.8B-GGUF/resolve/02969629feae5b30a9c084179517a5de188f8862/Hy-MT3-1.8B-Q8_0.gguf' 'translation.gguf' $hash
        Move-Item -LiteralPath $weights -Destination $gguf
    } elseif ((Get-FileHash -LiteralPath $gguf).Hash -ne $hash) { throw 'Move unexpected translation.gguf aside and retry.' }
    Install-SpeechModel 'tts-models' 'kokoro-int8-en-v0_19' 'c9f0dd393615805b0bab050c340834d5e684e732aec91c0e860cd30e982c08bd' @('tokens.txt','voices.bin','espeak-ng-data','model.int8.onnx')
    if (!$TextOnly) {
        Install-SpeechModel 'asr-models' 'sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8' '45894326b0394a80b928be7f80dad937e94275acd0ebbd8de356c95f4d539f9d' @('tokens.txt','encoder.int8.onnx','encoder.int8.weights','decoder.int8.onnx','joiner.int8.onnx')
    }
    Write-Host 'CyberVoice models ready.'
} finally {
    Remove-Item -LiteralPath $stage -Recurse -Force
}

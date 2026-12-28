@echo off
setlocal EnableExtensions DisableDelayedExpansion
set "ERRORLEVEL="
set "RANDOM="
set "wait=1"
set "textOnly="
set "dev="
set "status=1"
set "bin=%SystemRoot%\System32"
set "builds=https://github.com/LuwnFM/CyberVoice/actions/workflows/windows.yml"

:args
if "%~1"=="" goto start
if /i "%~1"=="-NoPause" goto noPause
if /i "%~1"=="-TextOnly" goto textOnly
if /i "%~1"=="-Dev" goto dev
if /i "%~1"=="-Help" goto help
if /i "%~1"=="/?" goto help
echo Unknown option. Run setup.cmd -Help for usage.
exit /b 2

:noPause
set "wait="
shift
goto args

:textOnly
set "textOnly=1"
shift
goto args

:dev
set "dev=1"
shift
goto args

:help
echo setup.cmd [-TextOnly] [-NoPause] [-Dev]
echo   -TextOnly  Skip microphone recognition. Run again without it to add dictation.
echo   -NoPause   Return immediately when finished.
echo   -Dev       Install models in a source checkout for local builds.
exit /b 0

:start
pushd "%~dp0" || goto finish
if defined dev goto prepare
if exist "cybervoice.exe" goto prepare
echo CyberVoice.exe is missing. This may be the source archive.
echo Open the latest successful main build and download CyberVoice-windows-x64:
echo %builds%
echo Extract the entire ZIP into a new folder. Run setup.cmd next to cybervoice.exe.
echo For development from source use setup.cmd -Dev.
set "status=2"
goto leave

:prepare
for %%F in (curl.exe tar.exe certutil.exe findstr.exe) do (
    if not exist "%bin%\%%F" (
        echo Required Windows tool is missing: %%F
        goto leave
    )
)
set "stage=.setup-%RANDOM%-%RANDOM%"
mkdir "%stage%" || goto leave
call :install
set "status=%errorlevel%"
rmdir /s /q "%stage%"
if not "%status%"=="0" goto leave
echo CyberVoice models ready.
if not defined dev echo Start cybervoice.exe.

:leave
popd
:finish
if not "%status%"=="0" echo Setup did not complete. See README.md.
if defined wait pause
exit /b %status%

:install
if not exist "models\" (
    mkdir "models" || exit /b 1
)
call :runtime || exit /b 1
call :translation || exit /b 1
call :speech tts-models kokoro-int8-en-v0_19 c9f0dd393615805b0bab050c340834d5e684e732aec91c0e860cd30e982c08bd "tokens.txt voices.bin espeak-ng-data\phondata model.int8.onnx" || exit /b 1
if defined textOnly exit /b 0
call :speech asr-models sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8 45894326b0394a80b928be7f80dad937e94275acd0ebbd8de356c95f4d539f9d "tokens.txt bpe.vocab encoder.int8.onnx encoder.int8.weights decoder.int8.onnx joiner.int8.onnx" || exit /b 1
exit /b 0

:runtime
set "files=llama-server.exe llama-server-impl.dll llama.dll ggml.dll ggml-base.dll"
if exist "runtime" (
    call :checkFiles "runtime" "%files%" || exit /b 1
    exit /b 0
)
call :download "https://github.com/ggml-org/llama.cpp/releases/download/b13735/llama-b13735-bin-win-cpu-x64.zip" "llama.zip" 00c6c040dd4937e81dd1a0c9960a2e7c26d6b72eb80c0c69d4c42e1f679c21fc || exit /b 1
mkdir "%stage%\runtime" || exit /b 1
"%bin%\tar.exe" -xf "%stage%\llama.zip" -C "%stage%\runtime" || exit /b 1
call :checkFiles "%stage%\runtime" "%files%" || exit /b 1
move "%stage%\runtime" "runtime" >nul || exit /b 1
exit /b 0

:translation
set "sha=03e246991a57d31fe01ac203331e032eabd327ffd0098e570411b811f6119af8"
if exist "models\translation.gguf" (
    call :verify "models\translation.gguf" "%sha%" || exit /b 1
    exit /b 0
)
call :download "https://huggingface.co/tencent/Hy-MT3-1.8B-GGUF/resolve/02969629feae5b30a9c084179517a5de188f8862/Hy-MT3-1.8B-Q8_0.gguf" "translation.gguf" "%sha%" || exit /b 1
move "%stage%\translation.gguf" "models\translation.gguf" >nul || exit /b 1
exit /b 0

:speech
if exist "models\%~2" (
    call :checkFiles "models\%~2" "%~4" || exit /b 1
    exit /b 0
)
call :download "https://github.com/k2-fsa/sherpa-onnx/releases/download/%~1/%~2.tar.bz2" "%~2.tar.bz2" "%~3" || exit /b 1
"%bin%\tar.exe" -xf "%stage%\%~2.tar.bz2" -C "%stage%" || exit /b 1
call :checkFiles "%stage%\%~2" "%~4" || exit /b 1
move "%stage%\%~2" "models\%~2" >nul || exit /b 1
exit /b 0

:checkFiles
for %%F in (%~2) do (
    if not exist "%~1\%%F" (
        echo Missing %~1\%%F. Move the incomplete folder aside and retry.
        exit /b 1
    )
)
echo Found %~1
exit /b 0

:download
echo Downloading %~2
"%bin%\curl.exe" -q --fail --location --proto "=https" --proto-redir "=https" --retry 3 --output "%stage%\%~2" "%~1" || exit /b 1
call :verify "%stage%\%~2" "%~3" || exit /b 1
exit /b 0

:verify
echo Checking SHA-256 of %~1
"%bin%\certutil.exe" -hashfile "%~1" SHA256 >"%stage%\hash.txt" || exit /b 1
"%bin%\findstr.exe" /i /l /x /c:"%~2" "%stage%\hash.txt" >nul || (
    echo SHA-256 mismatch for %~1. Move the unexpected file aside and retry.
    exit /b 1
)
exit /b 0

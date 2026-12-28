@echo off
setlocal EnableExtensions DisableDelayedExpansion
set "ERRORLEVEL="
set "RANDOM="
set "wait=1"
set "textOnly="
set "noPhonon="
set "voicesOnly="
set "dev="
set "status=1"
set "bin=%SystemRoot%\System32"
set "builds=https://github.com/LuwnFM/CyberVoice/actions/workflows/windows.yml"

:args
if "%~1"=="" goto start
if /i "%~1"=="-NoPause" goto noPause
if /i "%~1"=="-TextOnly" goto textOnly
if /i "%~1"=="-VoicesOnly" goto voicesOnly
if /i "%~1"=="-NoPhonon" goto noPhonon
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

:voicesOnly
set "voicesOnly=1"
shift
goto args

:noPhonon
set "noPhonon=1"
shift
goto args

:dev
set "dev=1"
shift
goto args

:help
echo setup.cmd [-TextOnly] [-NoPause] [-NoPhonon] [-VoicesOnly] [-Dev]
echo   -TextOnly  Skip microphone recognition. Run again without it to add dictation.
echo   -NoPause   Return immediately when finished.
echo   -VoicesOnly Download or recheck the Phonon pack only.
echo   -NoPhonon Skip streaming voices and install Kokoro only for speech.
echo   -Dev       Install models in a source checkout for local builds.
exit /b 0

:start
pushd "%~dp0" || goto finish
set "exe=.\cybervoice.exe"
if exist "%exe%" goto prepare
if defined dev (
    cargo build --locked --manifest-path src-tauri\Cargo.toml --bin cybervoice || goto leave
    set "exe=src-tauri\target\debug\cybervoice.exe"
    goto prepare
)
echo CyberVoice.exe is missing. This may be the source archive.
echo Open the latest successful main build and download CyberVoice-windows-x64:
echo %builds%
echo Extract the entire ZIP into a new folder. Run setup.cmd next to cybervoice.exe.
echo For development from source use setup.cmd -Dev.
set "status=2"
goto leave

:prepare
for %%F in (curl.exe certutil.exe findstr.exe) do (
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
if defined voicesOnly (
    echo Phonon voices ready.
    goto leave
)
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
if defined voicesOnly goto phonon
call :translation || exit /b 1
call :speech tts-models kokoro-int8-en-v0_19 c9f0dd393615805b0bab050c340834d5e684e732aec91c0e860cd30e982c08bd "tokens.txt voices.bin espeak-ng-data\phondata model.int8.onnx" || exit /b 1
if not defined noPhonon call :phonon || exit /b 1
if defined textOnly exit /b 0
call :speech asr-models sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8 45894326b0394a80b928be7f80dad937e94275acd0ebbd8de356c95f4d539f9d "tokens.txt bpe.vocab encoder.int8.onnx encoder.int8.weights decoder.int8.onnx joiner.int8.onnx" || exit /b 1
exit /b 0

:phonon
set "pack=phonon-31m-en"
set "weights=https://huggingface.co/gradium/phonon-31m-en/resolve/a924866d9e6e2ad91fc3c797d3ef28587f021026"
set "voices=https://huggingface.co/gradium/phonon-voices/resolve/48cc4f312168a83651a71485b58640f09ad4bc36"
if not exist "models\%pack%" mkdir "%stage%\%pack%\voices" || exit /b 1
call :phononFile "%weights%/config.json" "config.json" b5d0f88353638370d94035b7d73d7d6577c0554d78f8d7ecfd40490aae39ae85 || exit /b 1
call :phononFile "%weights%/default-voice.safetensors" "default-voice.safetensors" dc537478eaadc1a5257fcda2e3501ab81e14c111a5d95a5838f350db2afd0f1a || exit /b 1
call :phononFile "%weights%/model.q8.gguf" "model.q8.gguf" a7d9aad2cd6dc66473f24a08bc6d2939030ef4d751ef82349361fbef3272dbae || exit /b 1
call :phononFile "%weights%/tokenizer.json" "tokenizer.json" 691a00068fa7b989f2f3e5ae5daa2d1a5bb319f2d5360deafcfb19a8bb6e7936 || exit /b 1
call :phononFile "%voices%/voices/nGzMHMPAWGaJFHOo.safetensors" "voices\Delia.safetensors" a0c3dcb91b2247eca56536be9ae8e8becc1c807b1136c5fe101552d6a155b24a || exit /b 1
call :phononFile "%voices%/voices/LMDIYE0Oa377Qh6Z.safetensors" "voices\Easton.safetensors" 45c582673cb20edb04ddcca2b5a8865ddfb0a82599efadb269021e87d20fbdd4 || exit /b 1
call :phononFile "%voices%/voices/YyKcxPG7iIgS3jsK.safetensors" "voices\Hugh.safetensors" 3169d74b47a54d1eb15e4c243f56393abe9fe90c7e1c308ecf96ee67618b152a || exit /b 1
call :phononFile "%voices%/voices/6PWnV0Nq4wu7RVBT.safetensors" "voices\Maeve.safetensors" 56494ee67d533ad227ff0dfd0b1c13ff5aa91f1ad6e596e66c2986ba3005e844 || exit /b 1
call :phononFile "%voices%/voices/d9XCyhjo4JhkHF1d.safetensors" "voices\Miles.safetensors" eab20e4f159b48cfbc01b1885804e24f681f80e7a64f909182763a4e3361bee8 || exit /b 1
call :phononFile "%voices%/voices/NbpkqMVS3CJeq2j8.safetensors" "voices\Zoey.safetensors" 97c7f8c253413574406ab80dd23f49c3ebb2517163b00a9bf86b9c4cf43e7e23 || exit /b 1
if not exist "models\%pack%" move "%stage%\%pack%" "models\%pack%" >nul || exit /b 1
exit /b 0

:phononFile
if exist "models\%pack%" (
    call :verify "models\%pack%\%~2" "%~3" || exit /b 1
    exit /b 0
)
call :download "%~1" "%~nx2" "%~3" || exit /b 1
move "%stage%\%~nx2" "%stage%\%pack%\%~2" >nul || exit /b 1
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
echo Extracting %~2
start "" /wait "%exe%" --unpack-model "%stage%" "%~2"
if errorlevel 1 (
    echo Cannot unpack %~2. Use cybervoice.exe from the same ZIP as setup.cmd.
    exit /b 1
)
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

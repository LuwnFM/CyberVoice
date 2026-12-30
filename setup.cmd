@echo off
setlocal EnableExtensions DisableDelayedExpansion
set "ERRORLEVEL="
set "RANDOM="
set "wait=1"
set "more="
set "fastOnly="
set "textOnly="
set "voicesOnly="
set "dev="
set "status=1"
set "bin=%SystemRoot%\System32"
set "builds=https://github.com/LuwnFM/CyberVoice/actions/workflows/windows.yml"

:args
if "%~1"=="" goto start
if /i "%~1"=="-NoPause" goto noPause
if /i "%~1"=="-MoreVoices" goto more
if /i "%~1"=="-FastOnly" goto fastOnly
if /i "%~1"=="-TextOnly" goto textOnly
if /i "%~1"=="-VoicesOnly" goto voicesOnly
if /i "%~1"=="-Dev" goto dev
if /i "%~1"=="-Help" goto help
if /i "%~1"=="/?" goto help
echo Unknown option. Run setup.cmd -Help for usage.
exit /b 2

:noPause
set "wait="
shift
goto args

:more
set "more=1"
shift
goto args

:fastOnly
set "fastOnly=1"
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

:dev
set "dev=1"
shift
goto args

:help
echo setup.cmd [-MoreVoices] [-FastOnly] [-TextOnly] [-NoPause] [-VoicesOnly] [-Dev]
echo   -MoreVoices Add extra Phonon voices and Piper VCTK.
echo   -FastOnly  Skip Hy-MT3. Run again without it for both profiles.
echo   -TextOnly  Skip microphone recognition. Run again without it to add dictation.
echo   -NoPause   Return immediately when finished.
echo   -VoicesOnly Download or recheck the Phonon pack only.
echo   -Dev       Install models in a source checkout for local builds.
exit /b 0

:start
pushd "%~dp0" || goto finish
set "exe=.\cybervoice.exe"
if exist "%exe%" goto prepare
if defined dev goto prepare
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
call :phonon || exit /b 1
if defined more (
    call :extra || exit /b 1
    call :piperRuntime || exit /b 1
    call :piper || exit /b 1
)
if defined voicesOnly exit /b 0
call :opus || exit /b 1
if not defined fastOnly call :translation || exit /b 1
if defined textOnly exit /b 0
call :gigaam || exit /b 1
exit /b 0

:gigaam
set "pack=gigaam-v4"
set "weights=https://huggingface.co/istupakov/gigaam-v4-onnx/resolve/8dc5855a691fb7f77081a46bf74c33980647c137"
if not exist "models\%pack%" mkdir "%stage%\%pack%" || exit /b 1
call :modelFile "%weights%/config.json" "config.json" 90a6eaf3b2c8de5b64cd42cebd7b7816a0cec6d75cc175b6647b84b1a0649b7d || exit /b 1
call :modelFile "%weights%/v4_rnnt_encoder.int8.onnx" "v4_rnnt_encoder.int8.onnx" 2709bd3955d33d3f966e2ede092f957bf629010f48fbc120e3773343d8c7f922 || exit /b 1
call :modelFile "%weights%/v4_rnnt_e2e_decoder.int8.onnx" "v4_rnnt_e2e_decoder.int8.onnx" 8a2c5bda3f593e74edca88a63fc1fc29925a78f37ca31ec4a1183ba6449d6612 || exit /b 1
call :modelFile "%weights%/v4_rnnt_e2e_joint.int8.onnx" "v4_rnnt_e2e_joint.int8.onnx" b8a9206d22d64530a1ec8171f5a346da40da12f7af5d3a02d49c6fd0e4b19d03 || exit /b 1
call :modelFile "%weights%/v4_rnnt_e2e_vocab.txt" "v4_rnnt_e2e_vocab.txt" 4af4f59269ff664ea6a55838b12fa0cb5e07bd5e019202b4d38b3fbc9275e923 || exit /b 1
if not exist "models\%pack%" move "%stage%\%pack%" "models\%pack%" >nul || exit /b 1
exit /b 0

:opus
set "pack=opus-ru-en"
set "weights=https://huggingface.co/sankity/opus-mt-ru-en-ct2-int8/resolve/414324ea25bfde79f656e5ee2b7e36ca6acb6436"
if not exist "models\%pack%" mkdir "%stage%\%pack%" || exit /b 1
call :modelFile "%weights%/config.json" "config.json" 8aea4e5df7a25e824bdeb73b97f969c56ef13e1cd6ff74cd64f886311099daa8 || exit /b 1
call :modelFile "%weights%/model.bin" "model.bin" 0efde44155f1d73b07d81bae640d9cca79657c6ade8e338d0862e34c30ffeee9 || exit /b 1
call :modelFile "%weights%/source.spm" "source.spm" 745998e51ba5b058e38b7ac7765c25c43ed5c1c39cc92b27163b9b2e323c9d7c || exit /b 1
call :modelFile "%weights%/target.spm" "target.spm" 16bebef1389a0b8ab452772c4e35b9e605e5713f8ac7baa71ca701394eaa086d || exit /b 1
call :modelFile "%weights%/shared_vocabulary.json" "shared_vocabulary.json" bf1812383ed402163a2ed1b553e175e7db96a54ed68b6c15566018fdf945ed99 || exit /b 1
if not exist "models\%pack%" move "%stage%\%pack%" "models\%pack%" >nul || exit /b 1
exit /b 0

:phonon
set "pack=phonon-31m-en"
set "weights=https://huggingface.co/gradium/phonon-31m-en/resolve/a924866d9e6e2ad91fc3c797d3ef28587f021026"
set "voices=https://huggingface.co/gradium/phonon-voices/resolve/48cc4f312168a83651a71485b58640f09ad4bc36"
if not exist "models\%pack%" mkdir "%stage%\%pack%\voices" || exit /b 1
call :modelFile "%weights%/config.json" "config.json" b5d0f88353638370d94035b7d73d7d6577c0554d78f8d7ecfd40490aae39ae85 || exit /b 1
call :modelFile "%weights%/default-voice.safetensors" "default-voice.safetensors" dc537478eaadc1a5257fcda2e3501ab81e14c111a5d95a5838f350db2afd0f1a || exit /b 1
call :modelFile "%weights%/model.q8.gguf" "model.q8.gguf" a7d9aad2cd6dc66473f24a08bc6d2939030ef4d751ef82349361fbef3272dbae || exit /b 1
call :modelFile "%weights%/tokenizer.json" "tokenizer.json" 691a00068fa7b989f2f3e5ae5daa2d1a5bb319f2d5360deafcfb19a8bb6e7936 || exit /b 1
call :modelFile "%voices%/voices/nGzMHMPAWGaJFHOo.safetensors" "voices\Delia.safetensors" a0c3dcb91b2247eca56536be9ae8e8becc1c807b1136c5fe101552d6a155b24a || exit /b 1
call :modelFile "%voices%/voices/LMDIYE0Oa377Qh6Z.safetensors" "voices\Easton.safetensors" 45c582673cb20edb04ddcca2b5a8865ddfb0a82599efadb269021e87d20fbdd4 || exit /b 1
call :modelFile "%voices%/voices/YyKcxPG7iIgS3jsK.safetensors" "voices\Hugh.safetensors" 3169d74b47a54d1eb15e4c243f56393abe9fe90c7e1c308ecf96ee67618b152a || exit /b 1
call :modelFile "%voices%/voices/6PWnV0Nq4wu7RVBT.safetensors" "voices\Maeve.safetensors" 56494ee67d533ad227ff0dfd0b1c13ff5aa91f1ad6e596e66c2986ba3005e844 || exit /b 1
call :modelFile "%voices%/voices/d9XCyhjo4JhkHF1d.safetensors" "voices\Miles.safetensors" eab20e4f159b48cfbc01b1885804e24f681f80e7a64f909182763a4e3361bee8 || exit /b 1
call :modelFile "%voices%/voices/NbpkqMVS3CJeq2j8.safetensors" "voices\Zoey.safetensors" 97c7f8c253413574406ab80dd23f49c3ebb2517163b00a9bf86b9c4cf43e7e23 || exit /b 1
if not exist "models\%pack%" move "%stage%\%pack%" "models\%pack%" >nul || exit /b 1
exit /b 0

:extra
set "pack=phonon-extra"
set "weights=https://huggingface.co/gradium/phonon-voices/resolve/6eb682034a8b7ddf8b0cc14664975b93f1bcb403"
if not exist "models\%pack%" mkdir "%stage%\%pack%" || exit /b 1
call :modelFile "%weights%/voices/NIWIOv5vTi5eRMj8.safetensors" "Juniper.safetensors" 444378eb06b7c492b86e8fc7d13e4db1a3c0cf3e68891a960bf6f0a41a13ef35 || exit /b 1
call :modelFile "%weights%/voices/vjFyp2BcCyTlUmYb.safetensors" "Everly.safetensors" 958ea94da14f46dd48c7f64adac11ed2ad2aa45f7ccd165dfebab5272664402e || exit /b 1
call :modelFile "%weights%/voices/4SZHfMpw-p46Ywgs.safetensors" "Harper.safetensors" 6b3da6e2d796a20c51af892c482bd6509fb88267a221aff83c870843dee2a123 || exit /b 1
call :modelFile "%weights%/voices/bXwrkHhURL1VFJdG.safetensors" "Hadley.safetensors" a879938aa9a2df0a8220bdadef88137929f71e887bd91e7db205bd5fa11661d2 || exit /b 1
call :modelFile "%weights%/voices/Bla6SbVMczYnOhfK.safetensors" "Marlowe.safetensors" f739e8c4c76ee7f92e7c94a82002748c8cd22e99582ac49f7b9b94cd63786e18 || exit /b 1
call :modelFile "%weights%/voices/D6COLz20Hw7uh3UK.safetensors" "Brooklyn.safetensors" b7bf782fc1bc8b4f6200becee34d2b40f97a11bdcea0d0385e0880a3d70fda8f || exit /b 1
call :modelFile "%weights%/voices/40QrMVgAxFiUnP9f.safetensors" "Micah.safetensors" 0de1098d1051686a138d068e83ff09deb5053328bc74ec9541a1fdb90bfc24da || exit /b 1
call :modelFile "%weights%/voices/0zLApsZfVLLNaEGl.safetensors" "Trevor.safetensors" dc1341c8937af5534e6bbcc5c0fc5e7c10312229b59061228074f93683fe2261 || exit /b 1
call :modelFile "%weights%/voices/_6Aslh2DxfmnRLmP.safetensors" "Russell.safetensors" beae9e4030efce0a935fcb0f807dc0784d598bcaa87ad4aacb047436b1eaa411 || exit /b 1
call :modelFile "%weights%/voices/qIxlZ7Ei8KvWlyQH.safetensors" "Preston.safetensors" 6e04b84d3ae8751b22bca0a4f63936f9cb648f4f2182b2d0788071ea1c0b68a1 || exit /b 1
call :modelFile "%weights%/voices/6MFfc37kq0sBjBjy.safetensors" "Sterling.safetensors" 0447c106505097813fd0101518973934e288341b187adbfb2d0bf9b4c9a0c02e || exit /b 1
call :modelFile "%weights%/voices/GgfEkEJtxZR7gnpy.safetensors" "Freya.safetensors" eb3cd47418349e618408c16bea7153988b3ad04b41a6033039dd474a9a4dcd23 || exit /b 1
call :modelFile "%weights%/voices/uem82D50GRv2Dwma.safetensors" "Pippa.safetensors" d41a8f01d6e33450f1ce062d332914da10beee99e585dab531750706f187c48a || exit /b 1
call :modelFile "%weights%/voices/y9bQqIDnyxwqK01t.safetensors" "Elodie-Rose.safetensors" 21eade9d83b2e66b9364e1b6cd999a3a6704c000a71f27f34e05ace5cdfd58bb || exit /b 1
call :modelFile "%weights%/voices/gDT1nz7Ie36ZhL-C.safetensors" "Imogen.safetensors" 1980ab3c35fa98a25b5f3b5e643fd852e14ca8a12a4a26b06aaf1abf2a8c68b1 || exit /b 1
call :modelFile "%weights%/voices/m9MxpY6IUGXtWp76.safetensors" "Lottie.safetensors" a906ebf17e43fded12b3d6bd077abb2df33bc86eff51c1beeb82e5d416527db3 || exit /b 1
call :modelFile "%weights%/voices/gfP44RlHwr2kEwk7.safetensors" "Bryony.safetensors" bcc207a73b7885e45b49ab633d3377a10158292e3a7cef9cd6764ad107f1cb9b || exit /b 1
call :modelFile "%weights%/voices/4rdlkbxRv4m3UQTW.safetensors" "Tilly.safetensors" 1825368996affd46d115dc77a8e3b0b07dbc375e86109f8e3db44897d842c079 || exit /b 1
call :modelFile "%weights%/voices/X6NceqF285Gr04gb.safetensors" "Alfie.safetensors" 4de75497fff3030168e8aa6dca23ffeb332b1bc8c25d0bf3507ceadac953ae9c || exit /b 1
call :modelFile "%weights%/voices/zUCxzrOrugTSis03.safetensors" "Edwin.safetensors" ff1d0735b8b45710462b1d1f846da040f970c6eb62c7c2f36dbfb8e5bde74f1e || exit /b 1
call :modelFile "%weights%/voices/JOW0vchyswkQUMDS.safetensors" "Spencer.safetensors" cc9ac1107b0ffce282374a19beb7bfa95847724e6b7afbac991b4ae4277d5e6d || exit /b 1
call :modelFile "%weights%/voices/dME3IWyZBvmh1n1q.safetensors" "Toby.safetensors" 09ab315c7f4b72b4d71e66cb756184cedfb1f14d222d096e115bf95bfe7b29dc || exit /b 1
call :modelFile "%weights%/voices/Zn7g6NxLqXlJb7Qi.safetensors" "Teddy.safetensors" baea0ea9506f3237a5ebfc61afb7c72dbd189c5603b199ef42fbb00dbda379e0 || exit /b 1
call :modelFile "%weights%/voices/CF0NgaMwHMMrHZn0.safetensors" "Reuben.safetensors" dc537478eaadc1a5257fcda2e3501ab81e14c111a5d95a5838f350db2afd0f1a || exit /b 1
call :modelFile "%weights%/voices/xPDpsV3F592srkjA.safetensors" "Captain Silas Blackwater.safetensors" a09f615b0084980ebc4076d71550bf73ccd8d4df076bbbee4a9beb523a1379d9 || exit /b 1
call :modelFile "%weights%/voices/nOykTmcH9ydsGGIc.safetensors" "Morwenna of the Deep.safetensors" 2ff2db91e70648623df8d42c0dcd7c336b2f14cb4362d602a20f292a4d862154 || exit /b 1
call :modelFile "%weights%/voices/lX3LavMNdlIbgEHH.safetensors" "Old Mortlake.safetensors" d3f9429205e5906dcd3c78edaf7c9d5148c7e389e34c82c86f72f154adb5d923 || exit /b 1
call :modelFile "%weights%/voices/dGyGDKo2osj7h3s7.safetensors" "Azgorath.safetensors" 83900e020c14946426614c6553c5a138ba6277e1aaa69832223bd0f0f8b73893 || exit /b 1
call :modelFile "%weights%/voices/cXoIXJ2llS8S0WOW.safetensors" "Fennick the Young Elf.safetensors" a05944e4c69d61d10d66f689175ba0b081930df2d77b22f04d00ac40d3d69ecb || exit /b 1
call :modelFile "%weights%/voices/GXaSqMEmOg12OIYb.safetensors" "The Thing Under the Stairs.safetensors" bfa37bac98aefbb9de80f792c47d01a0f9e3b94e73776169040c249c8b722759 || exit /b 1
call :modelFile "%weights%/voices/xO8xQo3BrB8FuI6J.safetensors" "Vyrmathrax the Ancient.safetensors" 63ab4b15427844a804480a1603774262e8903dee33cb279e2749860dbfaedd10 || exit /b 1
call :modelFile "%weights%/voices/cYtsRSxV5q9IMehn.safetensors" "Grub the Ogre.safetensors" b30fa847686ec1eb6be8c5bea4b6a5c5076ea66c3ff053cf98210a155d8aad1e || exit /b 1
call :modelFile "%weights%/voices/gSgG5Tor0GPEnqzC.safetensors" "Master Aldric.safetensors" a83430cc022b85c83753f859f9e44f406651646dab994fced8ef7a9a88005971 || exit /b 1
call :modelFile "%weights%/voices/NIWoEurJHMJjyUTe.safetensors" "The Snow Queen.safetensors" bc8a8fcb95bb4f32d2d4376aa69d81b186b3ba2f8e9b6cb6a403b2b194590e85 || exit /b 1
call :modelFile "%weights%/voices/y2eiKxtQo2B67deU.safetensors" "Sir Bramwell.safetensors" b3cea6789aeb58822af16ba08c4e5105d7febb840dcb67b47f426c19d1a8f209 || exit /b 1
call :modelFile "%weights%/voices/QXNr0SvkukLB4wPq.safetensors" "Fairy Godmother.safetensors" f390c09f5e279c0f2171995a534b92f5ca5c83443906879da68fc27445f89d89 || exit /b 1
if not exist "models\%pack%" move "%stage%\%pack%" "models\%pack%" >nul || exit /b 1
exit /b 0

:piperRuntime
if exist "runtime\piper_tts\__init__.py" exit /b 0
if not exist "runtime\python.exe" (
    echo Missing runtime. Extract the full ZIP or build the runtime first.
    exit /b 1
)
call :download "https://files.pythonhosted.org/packages/3e/01/8554117faaccb410c6010df0ab1f5e4ed0d754b1127a6d531b80cdfbb855/piper_tts-1.9.3-cp39-abi3-win_amd64.whl" "piper.whl" afa19c21053251dfbcacf803b8ec56c34c905a25b75b65e7a5216ac6d711bf7c || exit /b 1
"runtime\python.exe" -I -m zipfile -e "%stage%\piper.whl" "%stage%\piper" || exit /b 1
move "%stage%\piper\piper_tts-1.9.3.dist-info" "runtime\" >nul || exit /b 1
move "%stage%\piper\piper_tts" "runtime\" >nul || exit /b 1
exit /b 0

:piper
set "pack=piper-vctk"
set "weights=https://huggingface.co/rhasspy/piper-voices/resolve/b35e8d70c72a6e090b48d2886a80bce91d8a9593/en/en_GB/vctk/medium"
if not exist "models\%pack%" mkdir "%stage%\%pack%" || exit /b 1
call :modelFile "%weights%/MODEL_CARD" "MODEL_CARD" ab7216e9aba1f493781c47fabab1078eeae2ea2b1ec29e41653249b007b959c0 || exit /b 1
call :modelFile "%weights%/en_GB-vctk-medium.onnx" "en_GB-vctk-medium.onnx" fc3d92d266b1a6c03af2a38215e0eee430ca7fb360f641d7c3dcb17c7670c0f3 || exit /b 1
call :modelFile "%weights%/en_GB-vctk-medium.onnx.json" "en_GB-vctk-medium.onnx.json" 8cc5a7678bf893c35cb6fde5d0812fb7e2b63e1eef54db250afd525277471f2d || exit /b 1
if not exist "models\%pack%" move "%stage%\%pack%" "models\%pack%" >nul || exit /b 1
exit /b 0

:modelFile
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

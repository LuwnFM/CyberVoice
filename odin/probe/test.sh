#!/usr/bin/env bash
# Linux x64 developer experiment. Use the same Sherpa build as the desktop.
set -euo pipefail
cd "$(dirname "$0")/../.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/sherpa"
cp odin/probe/main.odin "$work/"
cp "${1:?Pass the Sherpa 1.13.8 c-api.h path}" "$work/sherpa/c-api.h"
(
    cd "$work"
    echo '2a1b95084be8fd1deb3228fcad2fd3f7f0258b64582f7402281ec174c7b7f4ce  sherpa/c-api.h' | sha256sum -c -
    "${BINDGEN:-bindgen}" sherpa
    sed -i '/^package sherpa$/a foreign import lib "system:sherpa-onnx-c-api"' sherpa/sherpa/c-api.odin
)
lib="$PWD/src-tauri/target/release"
export LD_LIBRARY_PATH="$lib:${LD_LIBRARY_PATH:-}"
odin build "$work/main.odin" -file -out:"$work/probe" -extra-linker-flags:"-L$lib"
"$work/probe"
